//! Hub slot management, virtual camera config, studio node roles, and host audio preferences.

#[allow(unused_imports)]
use super::*;

pub(super) fn tablet_tournament_cache_root() -> PathBuf {
    let p = std::env::temp_dir().join("philive_tournament_charts");
    let _ = std::fs::create_dir_all(&p);
    p
}

#[cfg(unix)]
pub(super) fn unix_enumerate_lan_ipv4() -> Vec<(String, std::net::Ipv4Addr, std::net::Ipv4Addr)> {
    let mut out = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 || ifap.is_null() {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null() && !ifa.ifa_name.is_null() {
                let fam = (*ifa.ifa_addr).sa_family as i32;
                let flags = ifa.ifa_flags as i32;
                let is_up = (flags & libc::IFF_UP) != 0;
                let is_loopback = (flags & libc::IFF_LOOPBACK) != 0;
                if is_up && !is_loopback && fam == libc::AF_INET {
                    let name = std::ffi::CStr::from_ptr(ifa.ifa_name)
                        .to_string_lossy()
                        .into_owned();
                    if !is_ignored_adapter(&name, &name) {
                        let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                        let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                        if is_private_lan_ipv4(ip) {
                            let mask = if !ifa.ifa_netmask.is_null()
                                && (*ifa.ifa_netmask).sa_family as i32 == libc::AF_INET
                            {
                                let msin = &*(ifa.ifa_netmask as *const libc::sockaddr_in);
                                std::net::Ipv4Addr::from(u32::from_be(msin.sin_addr.s_addr))
                            } else {
                                std::net::Ipv4Addr::new(255, 255, 255, 0)
                            };
                            if !out.iter().any(|(_, existing, _)| *existing == ip) {
                                out.push((name, ip, mask));
                            }
                        }
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

pub fn list_valid_lan_ips() -> Vec<(String, String)> {
    let mut out = Vec::new();
    #[cfg(all(windows, feature = "server"))]
    {
        if let Ok(adapters) = ipconfig::get_adapters() {
            for adapter in adapters {
                if is_ignored_adapter(adapter.friendly_name(), adapter.description()) {
                    continue;
                }
                for ip in adapter.ip_addresses() {
                    if let IpAddr::V4(v4) = ip {
                        if is_private_lan_ipv4(*v4) {
                            let pair = (adapter.friendly_name().to_string(), v4.to_string());
                            if !out.iter().any(|(_, existing): &(String, String)| existing == &pair.1) {
                                out.push(pair);
                            }
                        }
                    }
                }
            }
        }
    }
    #[cfg(unix)]
    {
        for (name, ip, _) in unix_enumerate_lan_ipv4() {
            let ip_s = ip.to_string();
            if !out.iter().any(|(_, existing): &(String, String)| existing == &ip_s) {
                out.push((name, ip_s));
            }
        }
    }
    if out.is_empty() {
        let fallback = local_lan_ip();
        if fallback != "0.0.0.0" {
            out.push(("LAN".to_string(), fallback));
        }
    }
    out
}

pub(super) fn hub_broadcast_cmd(cmd: HostCmd) -> usize {
    let senders: Vec<mpsc::Sender<HostCmd>> = if let Ok(g) = hub_registry().lock() {
        g.senders.values().cloned().collect()
    } else {
        Vec::new()
    };
    let mut sent = 0;
    for tx in senders {
        if tx.send(cmd.clone()).is_ok() {
            sent += 1;
        }
    }
    sent
}

pub fn get_tournament_chart_briefing() -> Option<TournamentChartBriefing> {
    TOURNAMENT_CHART_BRIEFING
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub(super) fn parse_tournament_chart_briefing(
    chart_dir: &Path,
    chart_hash: &str,
    info: &ChartInfo,
) -> TournamentChartBriefing {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LiteRpeBpm {
        bpm: f64,
        start_time: crate::core::Triple,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LiteRpeNote {
        #[serde(rename = "type", default)]
        kind: u8,
        start_time: crate::core::Triple,
        #[serde(default)]
        end_time: Option<crate::core::Triple>,
        #[serde(default)]
        is_fake: u8,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LiteRpeLine {
        #[serde(default)]
        notes: Option<Vec<LiteRpeNote>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LiteRpeChart {
        #[serde(rename = "BPMList", alias = "bpmList")]
        bpm_list: Vec<LiteRpeBpm>,
        #[serde(default)]
        judge_line_list: Vec<LiteRpeLine>,
    }

    let chart_bytes = sanitize_rel_path(&info.chart)
        .map(|rel| std::fs::read(chart_dir.join(rel)))
        .unwrap_or_else(|| Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid chart path")))
        .or_else(|_| {
            if let Some(stem) = info.chart.strip_suffix(".pec") {
                if let Some(rel) = sanitize_rel_path(&format!("{stem}.json")) {
                    return std::fs::read(chart_dir.join(rel));
                }
            }
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no chart"))
        });

    // (time, end_time, kind: 0=Tap, 1=Hold, 2=Drag, 3=Flick)
    let mut notes: Vec<(f64, f64, u8)> = Vec::new();
    if let Ok(bytes) = chart_bytes {
        let fmt = crate::scene::GameScene::infer_chart_format(info, &bytes);
        match fmt {
            crate::info::ChartFormat::Rpe => {
                if let Ok(rpe) = serde_json::from_slice::<LiteRpeChart>(&bytes) {
                    let mut bpm = crate::core::BpmList::new(
                        rpe.bpm_list
                            .into_iter()
                            .map(|b| (b.start_time.beats(), b.bpm))
                            .collect(),
                    );
                    for line in rpe.judge_line_list {
                        for n in line.notes.unwrap_or_default() {
                            if n.is_fake != 0 {
                                continue;
                            }
                            let t0 = bpm.time(&n.start_time).max(0.0);
                            let (k, t1) = match n.kind {
                                1 => (0u8, t0),
                                2 => {
                                    let et = n.end_time.as_ref().map(|e| bpm.time(e)).unwrap_or(t0).max(t0);
                                    (1u8, et)
                                }
                                3 => (3u8, t0),
                                4 => (2u8, t0),
                                _ => continue,
                            };
                            notes.push((t0, t1, k));
                        }
                    }
                }
            }
            crate::info::ChartFormat::Pgr => {
                if let Ok(c) = crate::parse::parse_phigros(
                    &String::from_utf8_lossy(&bytes),
                    crate::core::ChartExtra::default(),
                ) {
                    for line in &c.lines {
                        for n in &line.notes {
                            if !n.fake {
                                let (k, et) = match n.kind {
                                    crate::core::NoteKind::Click => (0u8, n.time),
                                    crate::core::NoteKind::Hold { end_time, .. } => (1u8, end_time),
                                    crate::core::NoteKind::Drag => (2u8, n.time),
                                    crate::core::NoteKind::Flick => (3u8, n.time),
                                };
                                notes.push((n.time.max(0.0), et.max(n.time.max(0.0)), k));
                            }
                        }
                    }
                }
            }
            crate::info::ChartFormat::Pec => {
                if let Ok(c) = crate::parse::parse_pec(
                    &String::from_utf8_lossy(&bytes),
                    crate::core::ChartExtra::default(),
                ) {
                    for line in &c.lines {
                        for n in &line.notes {
                            if !n.fake {
                                let (k, et) = match n.kind {
                                    crate::core::NoteKind::Click => (0u8, n.time),
                                    crate::core::NoteKind::Hold { end_time, .. } => (1u8, end_time),
                                    crate::core::NoteKind::Drag => (2u8, n.time),
                                    crate::core::NoteKind::Flick => (3u8, n.time),
                                };
                                notes.push((n.time.max(0.0), et.max(n.time.max(0.0)), k));
                            }
                        }
                    }
                }
            }
            crate::info::ChartFormat::Pbc => {
                let mut r = crate::bin::BinaryReader::new(std::io::Cursor::new(&bytes));
                if let Ok(c) = r.read::<crate::core::Chart>() {
                    for line in &c.lines {
                        for n in &line.notes {
                            if !n.fake {
                                let (k, et) = match n.kind {
                                    crate::core::NoteKind::Click => (0u8, n.time),
                                    crate::core::NoteKind::Hold { end_time, .. } => (1u8, end_time),
                                    crate::core::NoteKind::Drag => (2u8, n.time),
                                    crate::core::NoteKind::Flick => (3u8, n.time),
                                };
                                notes.push((n.time.max(0.0), et.max(n.time.max(0.0)), k));
                            }
                        }
                    }
                }
            }
        }
    }

    notes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut type_counts = [0u32; 4];
    let mut max_end_t = 0.0f64;
    for &(t0, t1, k) in &notes {
        type_counts[(k as usize).min(3)] += 1;
        if t1 > max_end_t {
            max_end_t = t1;
        }
        if t0 > max_end_t {
            max_end_t = t0;
        }
    }

    let mut chord_notes = 0u32;
    for i in 0..notes.len() {
        let prev_same = i > 0 && (notes[i].0 - notes[i - 1].0).abs() <= 0.002;
        let next_same = i + 1 < notes.len() && (notes[i + 1].0 - notes[i].0).abs() <= 0.002;
        if prev_same || next_same {
            chord_notes += 1;
        }
    }

    let probed_audio_len = sanitize_rel_path(&info.music)
        .and_then(|rel| std::fs::read(chart_dir.join(rel)).ok())
        .and_then(|b| {
            sasa::AudioClip::probe_length(b.clone())
                .or_else(|| sasa::AudioClip::new(b).ok().map(|c| c.length()))
        })
        .unwrap_or(0.0);
    let track_length = probed_audio_len.max(max_end_t + 1.0).max(1.0);

    let mut peak_nps = 0u32;
    let mut peak_nps_time = 0.0f64;
    let mut l_idx = 0usize;
    for r_idx in 0..notes.len() {
        while l_idx < r_idx && notes[r_idx].0 - notes[l_idx].0 > 1.0 {
            l_idx += 1;
        }
        let win = (r_idx - l_idx + 1) as u32;
        if win > peak_nps {
            peak_nps = win;
            peak_nps_time = (notes[l_idx].0 + notes[r_idx].0) * 0.5;
        }
    }

    let total_notes = notes.len() as u32;
    let avg_nps = (total_notes as f64 / track_length.max(0.5)) as f32;

    const BINS: usize = 140;
    let bin_sec = (track_length / BINS as f64).max(0.05);
    let mut density_bins = vec![0.0f32; BINS];
    for &(t0, _, _) in &notes {
        let bi = ((t0 / track_length) * BINS as f64).floor().clamp(0.0, (BINS - 1) as f64) as usize;
        density_bins[bi] += (1.0 / bin_sec) as f32;
    }

    let cover_path = sanitize_rel_path(&info.illustration)
        .map(|rel| chart_dir.join(rel))
        .filter(|p| p.exists());

    TournamentChartBriefing {
        info: info.clone(),
        chart_hash: chart_hash.to_string(),
        cover_path,
        total_notes,
        type_counts,
        chord_notes,
        track_length,
        peak_nps,
        peak_nps_time,
        avg_nps,
        density_bins,
    }
}

pub(super) fn extract_chart_zip_to_cache(zip_path: &Path) -> Result<(PathBuf, String, ChartInfo)> {
    let raw = std::fs::read(zip_path)?;
    let mut hasher = Sha256::new();
    hasher.update(&raw);
    let chart_hash = hex::encode(&hasher.finalize()[..12]);
    let chart_dir = mirror_cache_root().join(&chart_hash);
    if !chart_dir.join(".complete").exists() {
        let _ = std::fs::remove_dir_all(&chart_dir);
        std::fs::create_dir_all(&chart_dir)?;
        let file = std::fs::File::open(zip_path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        if archive.len() > MAX_CHART_TRANSFER_FILES {
            let _ = std::fs::remove_dir_all(&chart_dir);
            anyhow::bail!("谱面压缩包条目过多");
        }
        let mut total_extracted: u64 = 0;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(clean_rel) = sanitize_rel_path(entry.name()) else {
                continue;
            };
            let out_path = chart_dir.join(clean_rel);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_file = std::fs::File::create(&out_path)?;
            let mut limited = entry.take(MAX_CHART_TRANSFER_FILE_BYTES + 1);
            let written = std::io::copy(&mut limited, &mut out_file)?;
            if written > MAX_CHART_TRANSFER_FILE_BYTES {
                let _ = std::fs::remove_dir_all(&chart_dir);
                anyhow::bail!("谱面压缩包单文件超出大小限制");
            }
            total_extracted = total_extracted.saturating_add(written);
            if total_extracted > MAX_CHART_TRANSFER_TOTAL_BYTES {
                let _ = std::fs::remove_dir_all(&chart_dir);
                anyhow::bail!("谱面压缩包解压总大小超出限制");
            }
        }
        std::fs::write(chart_dir.join(".complete"), b"ok")?;
    }
    flatten_single_subdir_if_needed(&chart_dir);
    let fallback_name = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let info = load_or_synthesize_chart_info(&chart_dir, fallback_name.as_deref())?;
    Ok((chart_dir, chart_hash, info))
}

/// If a custom chart archive was zipped as a single top-level folder (`MyChart/info.txt`),
/// flatten its contents into `chart_dir` so all relative asset paths resolve cleanly.
pub(crate) fn flatten_single_subdir_if_needed(chart_dir: &Path) {
    let entries: Vec<std::fs::DirEntry> = match std::fs::read_dir(chart_dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name() != ".complete" && e.file_name() != "__MACOSX")
            .collect(),
        Err(_) => return,
    };
    if entries.len() != 1 || !entries[0].path().is_dir() {
        return;
    }
    let sub = entries[0].path();
    if let Ok(sub_rd) = std::fs::read_dir(&sub) {
        for item in sub_rd.filter_map(|e| e.ok()) {
            let dst = chart_dir.join(item.file_name());
            let _ = std::fs::rename(item.path(), dst);
        }
        let _ = std::fs::remove_dir_all(&sub);
    }
}

fn find_file_case_insensitive(dir: &Path, wanted: &str) -> Option<String> {
    let clean = wanted.trim().trim_start_matches("./").trim_start_matches('/');
    if clean.is_empty() {
        return None;
    }
    if dir.join(clean).is_file() {
        return Some(clean.to_string());
    }
    let target_lower = clean.to_ascii_lowercase();
    let rd = std::fs::read_dir(dir).ok()?;
    for entry in rd.filter_map(|e| e.ok()) {
        if entry.file_type().ok().is_some_and(|ft| ft.is_file()) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.to_ascii_lowercase() == target_lower {
                return Some(name);
            }
        }
    }
    None
}

/// Loads `ChartInfo` from any standard or non-standard custom chart directory:
/// supports `info.yml`, `info.txt` (RPE/Phigros fan-made), `info.csv`, RPE JSON `META`,
/// and bare chart+audio+image directories; normalizes case-insensitive asset paths and
/// persists `info.yml` so downstream playback/sync/RePhi always succeed.
pub fn load_or_synthesize_chart_info(
    chart_dir: &Path,
    fallback_name: Option<&str>,
) -> Result<ChartInfo> {
    let mut info: Option<ChartInfo> = None;
    let info_yml = chart_dir.join("info.yml");
    let mut had_valid_yml = false;
    if info_yml.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&info_yml) {
            let clean = raw.trim_start_matches('\u{feff}');
            if let Ok(parsed) = serde_yaml::from_str::<ChartInfo>(clean) {
                info = Some(parsed);
                had_valid_yml = true;
            }
        }
    }

    // Fallback 1: RPE / Phigros fan-made `info.txt`
    if info.is_none() {
        let info_txt = find_file_case_insensitive(chart_dir, "info.txt")
            .map(|n| chart_dir.join(n));
        if let Some(txt_path) = info_txt {
            if let Ok(raw) = std::fs::read_to_string(&txt_path) {
                let mut ci = ChartInfo::default();
                for line in raw.trim_start_matches('\u{feff}').lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        let val = v.trim();
                        match k.trim().to_ascii_lowercase().as_str() {
                            "name" => ci.name = val.to_string(),
                            "level" => ci.level = val.to_string(),
                            "chart" => ci.chart = val.to_string(),
                            "song" | "music" => ci.music = val.to_string(),
                            "picture" | "illustration" | "image" => ci.illustration = val.to_string(),
                            "composer" => ci.composer = val.to_string(),
                            "charter" | "designer" => ci.charter = val.to_string(),
                            "illustrator" => ci.illustrator = val.to_string(),
                            "offset" => {
                                if let Ok(v) = val.parse::<f32>() {
                                    ci.offset = v;
                                }
                            }
                            "aspectratio" | "aspect_ratio" => {
                                if let Ok(v) = val.parse::<f32>() {
                                    if v.is_finite() && v > 0.2 {
                                        ci.aspect_ratio = v;
                                    }
                                }
                            }
                            "backgrounddim" | "background_dim" => {
                                if let Ok(v) = val.parse::<f32>() {
                                    ci.background_dim = v.clamp(0.0, 1.0);
                                }
                            }
                            "forceaspectratio" | "force_aspect_ratio" => {
                                ci.force_aspect_ratio = val.eq_ignore_ascii_case("true") || val == "1";
                            }
                            "holdpartialcover" | "hold_partial_cover" => {
                                ci.hold_partial_cover = val.eq_ignore_ascii_case("true") || val == "1";
                            }
                            _ => {}
                        }
                    }
                }
                info = Some(ci);
            }
        }
    }

    // Fallback 2: Legacy Phigros fan-made `info.csv`
    if info.is_none() {
        let info_csv = find_file_case_insensitive(chart_dir, "info.csv")
            .map(|n| chart_dir.join(n));
        if let Some(csv_path) = info_csv {
            if let Ok(raw) = std::fs::read_to_string(&csv_path) {
                let mut lines = raw.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty());
                if let (Some(hdr), Some(row)) = (lines.next(), lines.next()) {
                    let headers: Vec<String> = hdr.split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
                    let vals: Vec<&str> = row.split(',').map(|s| s.trim()).collect();
                    let mut ci = ChartInfo::default();
                    for (k, v) in headers.iter().zip(vals.iter()) {
                        match k.as_str() {
                            "chart" => ci.chart = (*v).to_string(),
                            "music" | "song" => ci.music = (*v).to_string(),
                            "image" | "picture" | "illustration" => ci.illustration = (*v).to_string(),
                            "name" => ci.name = (*v).to_string(),
                            "level" => ci.level = (*v).to_string(),
                            "composer" => ci.composer = (*v).to_string(),
                            "illustrator" => ci.illustrator = (*v).to_string(),
                            "designer" | "charter" => ci.charter = (*v).to_string(),
                            "aspectratio" => {
                                if let Ok(ar) = v.parse::<f32>() {
                                    if ar.is_finite() && ar > 0.2 {
                                        ci.aspect_ratio = ar;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    info = Some(ci);
                }
            }
        }
    }

    let mut ci = info.unwrap_or_default();

    // Auto-discover chart / audio / illustration files when missing or case-mismatched
    let mut all_files: Vec<String> = std::fs::read_dir(chart_dir)
        .ok()
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_type().ok().is_some_and(|ft| ft.is_file()))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    all_files.sort();

    if let Some(found) = find_file_case_insensitive(chart_dir, &ci.chart) {
        ci.chart = found;
    } else if let Some(auto_chart) = all_files.iter().find(|f| {
        let fl = f.to_ascii_lowercase();
        (fl.ends_with(".json") && fl != "extra.json" && fl != "meta.json") || fl.ends_with(".pec")
    }) {
        ci.chart = auto_chart.clone();
    }

    if let Some(found) = find_file_case_insensitive(chart_dir, &ci.music) {
        ci.music = found;
    } else if let Some(auto_music) = all_files.iter().find(|f| {
        let fl = f.to_ascii_lowercase();
        fl.ends_with(".mp3") || fl.ends_with(".ogg") || fl.ends_with(".wav") || fl.ends_with(".flac")
    }) {
        ci.music = auto_music.clone();
    }

    if let Some(found) = find_file_case_insensitive(chart_dir, &ci.illustration) {
        ci.illustration = found;
    } else if let Some(auto_img) = all_files.iter().find(|f| {
        let fl = f.to_ascii_lowercase();
        fl.ends_with(".png") || fl.ends_with(".jpg") || fl.ends_with(".jpeg") || fl.ends_with(".webp")
    }) {
        ci.illustration = auto_img.clone();
    }

    // Extract RPE `META` fields when metadata is missing or placeholder ("UK")
    if let Ok(chart_bytes) = std::fs::read(chart_dir.join(&ci.chart)) {
        if let Ok(text) = std::str::from_utf8(&chart_bytes) {
            let trimmed = text.trim_start_matches('\u{feff}').trim_start();
            if trimmed.starts_with('{') && trimmed.contains("\"META\"") {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    if let Some(meta) = v.get("META") {
                        if (ci.name.is_empty() || ci.name == "UK")
                            && meta.get("name").and_then(|x| x.as_str()).is_some_and(|s| !s.trim().is_empty())
                        {
                            ci.name = meta["name"].as_str().unwrap().trim().to_string();
                        }
                        if (ci.composer.is_empty() || ci.composer == "UK")
                            && meta.get("composer").and_then(|x| x.as_str()).is_some_and(|s| !s.trim().is_empty())
                        {
                            ci.composer = meta["composer"].as_str().unwrap().trim().to_string();
                        }
                        if (ci.charter.is_empty() || ci.charter == "UK")
                            && meta.get("charter").and_then(|x| x.as_str()).is_some_and(|s| !s.trim().is_empty())
                        {
                            ci.charter = meta["charter"].as_str().unwrap().trim().to_string();
                        }
                        if (ci.level.is_empty() || ci.level == "UK Lv.10")
                            && meta.get("level").and_then(|x| x.as_str()).is_some_and(|s| !s.trim().is_empty())
                        {
                            ci.level = meta["level"].as_str().unwrap().trim().to_string();
                        }
                        if ci.offset == 0.0 {
                            if let Some(off_ms) = meta.get("offset").and_then(|x| x.as_f64()) {
                                ci.offset = (off_ms / 1000.0) as f32;
                            }
                        }
                    }
                }
            }
        }
    }

    if (ci.name.is_empty() || ci.name == "UK") && fallback_name.is_some_and(|s| !s.trim().is_empty()) {
        ci.name = fallback_name.unwrap().trim().to_string();
    }

    if !chart_dir.join(&ci.chart).is_file() {
        anyhow::bail!("谱面压缩包缺少有效谱面文件 (info.yml / info.txt / .json / .pec)");
    }

    if !had_valid_yml {
        if let Ok(yaml_str) = serde_yaml::to_string(&ci) {
            let _ = std::fs::write(&info_yml, yaml_str);
        }
    }
    Ok(ci)
}

pub fn host_tournament_import_pool_zips(paths: Vec<PathBuf>) -> Result<usize> {
    let mut added = 0usize;
    for p in paths {
        if let Ok((chart_dir, chart_hash, info)) = extract_chart_zip_to_cache(&p) {
            let brief = parse_tournament_chart_briefing(&chart_dir, &chart_hash, &info);
            crate::tournament::add_or_update_pool_chart(
                chart_hash,
                chart_dir,
                brief.cover_path,
                &info,
                brief.total_notes,
                brief.track_length,
                brief.avg_nps,
                brief.peak_nps,
            );
            added += 1;
        }
    }
    if added > 0 {
        hub_broadcast_tournament_sync();
    }
    Ok(added)
}

pub fn host_tournament_dispatch_pool_key(chart_key: &str) -> Result<String> {
    let Some(entry) = crate::tournament::get_pool_entry(chart_key) else {
        anyhow::bail!("图池中不存在该谱面");
    };
    let info = load_or_synthesize_chart_info(&entry.chart_dir, Some(&entry.title))?;
    host_tournament_dispatch_chart_dir_ex(entry.chart_dir, entry.chart_key, info, entry.is_blind)
}

pub fn host_tournament_select_chart_from_zip(zip_path: PathBuf) -> Result<String> {
    let (chart_dir, chart_hash, info) = extract_chart_zip_to_cache(&zip_path)?;
    host_tournament_dispatch_chart_dir(chart_dir, chart_hash, info)
}

pub fn host_tournament_dispatch_chart_dir(
    chart_dir: PathBuf,
    chart_hash: String,
    info: ChartInfo,
) -> Result<String> {
    let is_blind = crate::tournament::get_pool_entry(&chart_hash)
        .map(|e| e.is_blind)
        .unwrap_or(false);
    host_tournament_dispatch_chart_dir_ex(chart_dir, chart_hash, info, is_blind)
}

pub fn host_tournament_dispatch_chart_dir_ex(
    chart_dir: PathBuf,
    chart_hash: String,
    info: ChartInfo,
    blind_mode: bool,
) -> Result<String> {
    let chart_name = info.name.clone();
    crate::tournament::mark_new_round_dispatched();
    let briefing = parse_tournament_chart_briefing(&chart_dir, &chart_hash, &info);
    let brief_len = briefing.track_length;
    set_tournament_total_notes(briefing.total_notes);
    let cover_opt = briefing.cover_path.clone();
    if let Ok(mut g) = TOURNAMENT_CHART_BRIEFING.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(briefing);
    }
    if let Ok(mut g) = HOST_TOURNAMENT_CHART.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some((chart_dir.clone(), chart_hash.clone(), info.clone()));
    }
    // Commit previous round's scores if we were sitting on settlement when director picked next chart!
    TOURNAMENT_ROUND_PLAYING.store(false, Ordering::SeqCst);
    let was_in_settlement = TOURNAMENT_IN_SETTLEMENT.swap(false, Ordering::SeqCst);
    if let Ok(mut g) = hub_registry().lock() {
        if was_in_settlement && !g.round_committed {
            g.round_committed = true;
            for s in g.sessions.values_mut() {
                s.base_total_score = s.total_score;
            }
        }
        g.timelines.clear();
        g.round_committed = false;
        for s in g.sessions.values_mut() {
            s.chart_ready = false;
            s.perfect = 0;
            s.good = 0;
            s.bad = 0;
            s.miss = 0;
            s.combo = 0;
            s.max_combo = 0;
            s.live_acc = 100.0;
            s.live_score = 0;
            s.total_score = s.base_total_score;
        }
    }
    HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
    reset_barrier();
    HOST_TOURNAMENT_DELAY_MS.store(compute_tournament_delay_ms(), Ordering::SeqCst);

    // Pop any active EndingScene/GameScene on PC, light up shared artwork, and broadcast SMTC paused at 0:00!
    crate::track_window::clear_active_chart();
    set_preview_cover_path(cover_opt.clone());
    crate::track_window::set_preview_cover(cover_opt.clone());
    crate::smtc::set_paused_track(
        info.name.clone(),
        info.composer.clone(),
        info.level.clone(),
        cover_opt,
        brief_len,
    );
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.pending_launch = None;
            g.game_events.push_back(GameSyncEvent::ChartEnd);
        }
    }
    emit_studio_bus_event(StudioBusEvent::NormalGameEvent(GameSyncEvent::ChartEnd));

    let judge_mode = HOST_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed);
    let count = hub_broadcast_cmd(HostCmd::SendChart {
        chart_hash,
        chart_name: chart_name.clone(),
        info,
        chart_dir,
        judge_mode,
        blind_mode,
    });
    if blind_mode {
        push_toast(format!("已向 {count} 台设备下发初见谱（已防剧透隐藏）"), ToastKind::Ok);
    } else {
        push_toast(format!("已向 {count} 台设备下发赛事谱面《{chart_name}》"), ToastKind::Ok);
    }
    Ok(chart_name)
}

/// Imports a `.pez`/`.zip` chart into the local cache and pushes it to the connected tablet(s)
/// in Normal Mode (without toggling Tournament Mode).
pub fn host_send_chart_zip_to_tablet(zip_bytes: &[u8]) -> Result<String> {
    let mut hasher = Sha256::new();
    hasher.update(zip_bytes);
    let tmp_hash = hex::encode(&hasher.finalize()[..12]);
    let tmp = mirror_cache_root().join(format!("drop_{tmp_hash}.pez"));
    std::fs::write(&tmp, zip_bytes)?;
    let extracted = extract_chart_zip_to_cache(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let (chart_dir, chart_hash, info) = extracted?;
    let chart_name = info.name.clone();
    let judge_mode = HOST_TOURNAMENT_JUDGE_MODE.load(Ordering::Relaxed);
    let count = hub_broadcast_cmd(HostCmd::SendChart {
        chart_hash,
        chart_name: chart_name.clone(),
        info,
        chart_dir,
        judge_mode,
        blind_mode: false,
    });
    if count == 0 {
        anyhow::bail!("当前没有已连接的客户端");
    }
    push_toast(format!("已发送谱面《{chart_name}》到客户端 ({count} 台)"), ToastKind::Ok);
    Ok(chart_name)
}

pub fn host_tournament_start_all() -> Result<usize> {
    let Some((chart_dir, chart_hash, info)) = HOST_TOURNAMENT_CHART
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
    else {
        anyhow::bail!("尚未选择赛事谱面");
    };
    let clients = list_hub_clients();
    if clients.is_empty() {
        anyhow::bail!("当前没有已连接的设备");
    }
    HOST_TOURNAMENT_PAUSED.store(false, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_AT_MS.store(0, Ordering::SeqCst);
    HOST_TOURNAMENT_PAUSED_ACC_MS.store(0, Ordering::SeqCst);
    TOURNAMENT_IN_SETTLEMENT.store(false, Ordering::SeqCst);
    // Lock tournament broadcast delay at match start; frozen throughout unpaused gameplay!
    let delay_ms = compute_tournament_delay_ms();
    HOST_TOURNAMENT_DELAY_MS.store(delay_ms, Ordering::SeqCst);
    TOURNAMENT_ROUND_PLAYING.store(true, Ordering::SeqCst);
    if let Ok(mut g) = hub_registry().lock() {
        g.timelines.clear();
        g.round_committed = false;
        for s in g.sessions.values_mut() {
            s.perfect = 0;
            s.good = 0;
            s.bad = 0;
            s.miss = 0;
            s.combo = 0;
            s.max_combo = 0;
            s.live_acc = 100.0;
            s.live_score = 0;
            s.total_score = s.base_total_score;
        }
    }
    let target_host_ms = mono_ms() + 1500;
    reset_barrier();
    SYNC_START_LOCAL_MS.store(target_host_ms, Ordering::SeqCst);
    let sent = hub_broadcast_cmd(HostCmd::StartAt { target_host_ms });
    let mut host_cfg = sanitize_host_config(Config::default());
    host_cfg.judge_mode = host_tournament_judge_mode();
    if let Some(shared) = RECEIVER_SHARED.get() {
        if let Ok(mut g) = shared.lock() {
            g.game_events.clear();
            g.transfer_progress = None;
            g.pending_launch = Some((chart_dir, info.clone(), host_cfg.clone()));
        }
    }
    emit_studio_bus_event(StudioBusEvent::LaunchChart {
        chart_hash,
        info,
        config: host_cfg,
    });
    push_toast(format!("已下发开始比赛指令（{sent} 台设备，延迟已锁定 {delay_ms}ms）"), ToastKind::Ok);
    Ok(sent)
}

/// Computes complete tournament settlement data for all seats + detailed track judgements for `requested_slot`,
/// enabling instant 1-frame live player switching on the settlement screen for both PLG and PLT!
pub fn compute_tournament_settlement(requested_slot: u8) -> Option<TournamentSettlementSnapshot> {
    let total_notes_global = HOST_TOURNAMENT_TOTAL_NOTES.load(Ordering::Relaxed);
    let is_challenge = host_tournament_judge_mode() == crate::config::JudgeMode::Challenge;
    let g = hub_registry().lock().ok()?;
    if g.sessions.is_empty() {
        return None;
    }

    let mut sessions_sorted: Vec<&ClientSessionInfo> = g.sessions.values().collect();
    sessions_sorted.sort_by_key(|s| s.slot);

    let effective_slot = if sessions_sorted.iter().any(|s| s.slot == requested_slot) {
        requested_slot
    } else {
        sessions_sorted[0].slot
    };

    let track_length = if g.chart_track_length > 0.5 {
        g.chart_track_length
    } else {
        get_tournament_chart_briefing()
            .map(|b| b.track_length)
            .unwrap_or(180.0)
    };

    let mut players: Vec<TournamentPlayerSettlement> = Vec::with_capacity(sessions_sorted.len());
    let mut active_track_judgements: Vec<(f64, u8, f64, bool, u8)> = Vec::new();

    for sess in &sessions_sorted {
        let mut counts = [0u32; 4];
        let mut early_kind = [0u32; 4];
        let mut late_kind = [0u32; 4];
        let mut combo = 0u32;
        let mut max_combo = 0u32;
        let mut timed_diffs_ms: Vec<f64> = Vec::new();

        if let Some(tl) = g.timelines.get(&sess.slot) {
            for &(_ts, ref ev) in &tl.judgements {
                match *ev {
                    MirrorJudgeEvent::HoldStart {
                        time,
                        line_id,
                        note_id,
                        perfect,
                    } => {
                        let note_time = g
                            .chart_note_meta
                            .get(line_id as usize)
                            .and_then(|l| l.get(note_id as usize))
                            .map(|&(nt, _)| nt)
                            .unwrap_or(time);
                        let hdiff = (time - note_time).clamp(-0.5, 0.5);
                        let k = if perfect { 0usize } else { 1usize };
                        if hdiff < 0.0 {
                            early_kind[k] += 1;
                        } else if hdiff > 0.0 {
                            late_kind[k] += 1;
                        }
                        timed_diffs_ms.push(hdiff * 1000.0);
                        if sess.slot == effective_slot {
                            active_track_judgements.push((time, k as u8, hdiff, true, 1));
                        }
                    }
                    MirrorJudgeEvent::Judged {
                        time,
                        line_id,
                        note_id,
                        kind,
                        diff,
                    } => {
                        let k = (kind as usize).min(3);
                        counts[k] += 1;
                        if k <= 1 {
                            combo += 1;
                            if combo > max_combo {
                                max_combo = combo;
                            }
                        } else {
                            combo = 0;
                        }
                        let lane = g
                            .chart_note_meta
                            .get(line_id as usize)
                            .and_then(|l| l.get(note_id as usize))
                            .map(|&(_, ln)| ln)
                            .unwrap_or(0);
                        let has_timed_diff = lane == 0 && k <= 2;
                        if has_timed_diff {
                            if diff < 0.0 {
                                early_kind[k] += 1;
                            } else if diff > 0.0 {
                                late_kind[k] += 1;
                            }
                            timed_diffs_ms.push(diff * 1000.0);
                        }
                        if sess.slot == effective_slot {
                            let d = if lane != 0 && kind != 3 { f64::NAN } else { diff };
                            active_track_judgements.push((time, kind, d, false, lane));
                        }
                    }
                }
            }
        } else {
            counts = [sess.perfect, sess.good, sess.bad, sess.miss];
            max_combo = sess.max_combo;
        }

        let judged_sum = counts[0] + counts[1] + counts[2] + counts[3];
        let num_of_notes = total_notes_global.max(judged_sum).max(1);
        if num_of_notes > judged_sum {
            counts[3] += num_of_notes - judged_sum;
        }
        max_combo = max_combo.max(sess.max_combo).min(num_of_notes);

        let acc = (counts[0] as f64 + counts[1] as f64 * 0.65) / num_of_notes as f64;
        let score = if counts[0] == num_of_notes {
            1_000_000
        } else if is_challenge {
            (acc * 1_000_000.0).round().clamp(0.0, 1_000_000.0) as u32
        } else {
            let combo_part = (max_combo as f64 / num_of_notes as f64) * 100_000.0;
            (acc * 900_000.0 + combo_part).round().clamp(0.0, 1_000_000.0) as u32
        };

        let (avg_ms, std_ms) = if timed_diffs_ms.is_empty() {
            (0.0f32, 0.0f32)
        } else {
            let n = timed_diffs_ms.len() as f64;
            let mean = timed_diffs_ms.iter().sum::<f64>() / n;
            let var = timed_diffs_ms
                .iter()
                .map(|&v| {
                    let d = v - mean;
                    d * d
                })
                .sum::<f64>()
                / n;
            (mean as f32, var.max(0.0).sqrt() as f32)
        };

        let early = early_kind[0] + early_kind[1] + early_kind[2];
        let late = late_kind[0] + late_kind[1] + late_kind[2];
        let total_score = if g.round_committed {
            sess.total_score.max(score as u64)
        } else {
            sess.base_total_score + score as u64
        };

        players.push(TournamentPlayerSettlement {
            slot: sess.slot,
            seat: (b'A' + (sess.slot % 26)) as char,
            peer_ip: sess.peer_ip.clone(),
            player_name: sess.player_name.clone(),
            score,
            accuracy: acc,
            max_combo,
            num_of_notes,
            counts,
            early_kind,
            late_kind,
            early,
            late,
            std_ms,
            avg_ms,
            total_score,
            round_rank: 1,
            total_rank: 1,
            gap_to_first: 0,
            team: sess.team,
        });
    }

    // Rank by this round's score desc -> accuracy desc -> std_ms asc -> slot asc
    let mut round_order: Vec<usize> = (0..players.len()).collect();
    round_order.sort_by(|&a, &b| {
        players[b]
            .score
            .cmp(&players[a].score)
            .then_with(|| {
                players[b]
                    .accuracy
                    .partial_cmp(&players[a].accuracy)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                players[a]
                    .std_ms
                    .partial_cmp(&players[b].std_ms)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| players[a].slot.cmp(&players[b].slot))
    });
    let best_round_score = round_order.first().map(|&i| players[i].score).unwrap_or(0);
    for (rk, &idx) in round_order.iter().enumerate() {
        players[idx].round_rank = rk + 1;
        players[idx].gap_to_first = best_round_score.saturating_sub(players[idx].score);
    }

    let mut total_order: Vec<usize> = (0..players.len()).collect();
    total_order.sort_by(|&a, &b| {
        players[b]
            .total_score
            .cmp(&players[a].total_score)
            .then_with(|| players[a].slot.cmp(&players[b].slot))
    });
    for (rk, &idx) in total_order.iter().enumerate() {
        players[idx].total_rank = rk + 1;
    }

    let standings: Vec<TournamentPlayerSettlement> =
        round_order.into_iter().map(|i| players[i].clone()).collect();
    let active = standings
        .iter()
        .find(|p| p.slot == effective_slot)
        .cloned()
        .unwrap_or_else(|| standings[0].clone());

    Some(TournamentSettlementSnapshot {
        active_slot: active.slot,
        active,
        standings,
        track_length,
        active_track_judgements,
    })
}

pub(super) static HUB_REGISTRY: OnceCell<Mutex<HubRegistry>> = OnceCell::new();

pub(super) fn hub_registry() -> &'static Mutex<HubRegistry> {
    HUB_REGISTRY.get_or_init(|| Mutex::new(HubRegistry::default()))
}

pub fn set_hub_max_clients(max: usize) {
    if let Ok(mut g) = hub_registry().lock() {
        g.max_clients = max.clamp(1, 16);
    }
}

pub fn get_hub_max_clients() -> usize {
    hub_registry().lock().map(|g| g.max_clients).unwrap_or(1)
}

pub fn set_active_hub_slot(slot: u8) {
    if let Ok(mut g) = hub_registry().lock() {
        g.active_slot = slot;
    }
}

pub fn get_active_hub_slot() -> u8 {
    hub_registry().lock().map(|g| g.active_slot).unwrap_or(0)
}

pub fn list_hub_clients() -> Vec<ClientSessionInfo> {
    if let Ok(g) = hub_registry().lock() {
        let mut out: Vec<_> = g.sessions.values().cloned().collect();
        out.sort_by_key(|s| s.slot);
        out
    } else {
        Vec::new()
    }
}

/// Returns per-device tournament state sampled at the delayed broadcast playback time
/// `T_play = T_host - (max_rtt * 2 + 50ms)` so PLM stays 100% in sync with PLG, PLT, and audio.
/// PLD continues to call `list_hub_clients()` to show zero-delay live telemetry.
pub fn list_hub_clients_delayed() -> Vec<ClientSessionInfo> {
    let delayed_t = tournament_host_clock_sec().flatten();
    if let Ok(g) = hub_registry().lock() {
        let mut out: Vec<_> = g.sessions.values().cloned().collect();
        out.sort_by_key(|s| s.slot);
        if let Some(t_play) = delayed_t {
            for c in &mut out {
                if let Some(tl) = g.timelines.get(&c.slot) {
                    let idx = tl.snapshots.partition_point(|(ts, _)| *ts <= t_play);
                    if idx > 0 {
                        let snap = tl.snapshots[idx - 1].1;
                        c.live_acc = snap.live_acc;
                        c.live_score = snap.live_score;
                        c.combo = snap.combo;
                        c.total_score = snap.total_score;
                    } else {
                        c.live_acc = 100.0;
                        c.live_score = 0;
                        c.combo = 0;
                        c.total_score = c.base_total_score;
                    }
                }
            }
        }
        out
    } else {
        Vec::new()
    }
}

/// Returns all judgements for `slot` with event time `<= t_play` (used for instant 1-frame camera switch).
pub fn get_slot_judgements_up_to(slot: u8, t_play: f64) -> (usize, Vec<MirrorJudgeEvent>) {
    if let Ok(g) = hub_registry().lock() {
        if let Some(tl) = g.timelines.get(&slot) {
            let mut out = Vec::new();
            let mut count = 0usize;
            for (ts, ev) in &tl.judgements {
                if *ts <= t_play {
                    out.push(ev.clone());
                    count += 1;
                } else {
                    break;
                }
            }
            return (count, out);
        }
    }
    (0, Vec::new())
}

/// Returns newly-due judgements for `slot` starting from `cursor` up to `t_play`.
pub fn get_slot_judgements_from(slot: u8, cursor: usize, t_play: f64) -> (usize, Vec<MirrorJudgeEvent>) {
    if let Ok(g) = hub_registry().lock() {
        if let Some(tl) = g.timelines.get(&slot) {
            let start = cursor.min(tl.judgements.len());
            let mut out = Vec::new();
            let mut next = start;
            for (ts, ev) in &tl.judgements[start..] {
                if *ts <= t_play {
                    out.push(ev.clone());
                    next += 1;
                } else {
                    break;
                }
            }
            return (next, out);
        }
    }
    (cursor, Vec::new())
}

/// Returns the touch points recorded for `slot` at the delayed broadcast timestamp `t_play`.
pub fn get_slot_touches_at(slot: u8, t_play: f64) -> Vec<(f32, f32)> {
    if let Ok(g) = hub_registry().lock() {
        if let Some(tl) = g.timelines.get(&slot) {
            let mut best: Option<&Vec<(f32, f32)>> = None;
            for (ts, touches) in &tl.touches {
                if *ts <= t_play {
                    best = Some(touches);
                } else {
                    break;
                }
            }
            if let Some(t) = best {
                return t.clone();
            }
        }
    }
    Vec::new()
}

pub(super) fn hub_register_client(
    client_id: String,
    device: String,
    player_name: String,
    peer_ip: String,
    screen_w: u32,
    screen_h: u32,
    slot_hint: Option<u8>,
    cmd_tx: mpsc::Sender<HostCmd>,
    conn_seq: u64,
    kill_stream: Option<TcpStream>,
) -> Option<(u8, bool)> {
    let roster_entry = crate::tournament::lookup_roster(&client_id);
    let reserved_by_others = crate::tournament::reserved_roster_slots_except(&client_id);
    let mut g = hub_registry().lock().ok()?;
    let eff_name = roster_entry
        .as_ref()
        .map(|r| r.player_name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(player_name);
    let eff_team = roster_entry.as_ref().map(|r| r.team).unwrap_or(0);
    let saved_base = g.saved_scores.get(&client_id).copied().unwrap_or(0);

    if let Some(old_ks) = g.kill_streams.remove(&client_id) {
        let _ = old_ks.shutdown(std::net::Shutdown::Both);
    }

    if let Some(existing) = g.sessions.get_mut(&client_id) {
        existing.device = device;
        if !eff_name.trim().is_empty() || existing.player_name.trim().is_empty() {
            existing.player_name = eff_name;
        }
        if eff_team != 0 {
            existing.team = eff_team;
        }
        existing.peer_ip = peer_ip;
        existing.screen_w = screen_w;
        existing.screen_h = screen_h;
        existing.connected_at_ms = mono_ms();
        existing.online = true;
        existing.conn_seq = conn_seq;
        if existing.status.as_deref() == Some("重连中") {
            existing.status = None;
        }
        let slot = existing.slot;
        if let Some(ks) = kill_stream {
            g.kill_streams.insert(client_id.clone(), ks);
        }
        g.senders.insert(client_id, cmd_tx);
        return Some((slot, g.max_clients > 1));
    }
    if g.sessions.len() >= g.max_clients {
        if g.max_clients == 1 {
            // Normal Mode: evict any half-open zombie socket immediately so a fresh reconnect always succeeds.
            for (_, ks) in g.kill_streams.drain() {
                let _ = ks.shutdown(std::net::Shutdown::Both);
            }
            g.sessions.clear();
            g.senders.clear();
        } else if !TOURNAMENT_ROUND_PLAYING.load(Ordering::Relaxed) {
            if let Some(offline_cid) = g
                .sessions
                .iter()
                .filter(|(_, s)| !s.online)
                .min_by_key(|(_, s)| s.connected_at_ms)
                .map(|(cid, _)| cid.clone())
            {
                g.sessions.remove(&offline_cid);
                g.senders.remove(&offline_cid);
                g.kill_streams.remove(&offline_cid);
            }
        }
    }
    if g.sessions.len() >= g.max_clients {
        return None;
    }

    // If this device has a bound seat in tournament_roster.json and an UNBOUND device is sitting on it,
    // gracefully relocate the unbound device to a free unreserved seat so bound players always reclaim their seat!
    if let Some(ref bound) = roster_entry {
        let want = bound.preferred_slot;
        if (want as usize) < g.max_clients {
            let occupant_cid = g
                .sessions
                .iter()
                .find(|(_, s)| s.slot == want)
                .map(|(cid, _)| cid.clone());
            if let Some(occ_id) = occupant_cid {
                if crate::tournament::lookup_roster(&occ_id).is_none() {
                    let used: Vec<u8> = g.sessions.values().map(|s| s.slot).collect();
                    let alt = (0..g.max_clients as u8)
                        .find(|s| *s != want && !used.contains(s) && !reserved_by_others.contains(s))
                        .or_else(|| (0..g.max_clients as u8).find(|s| *s != want && !used.contains(s)));
                    if let Some(new_occ_slot) = alt {
                        if let Some(occ_sess) = g.sessions.get_mut(&occ_id) {
                            occ_sess.slot = new_occ_slot;
                        }
                    }
                }
            }
        }
    }

    let used_slots: Vec<u8> = g.sessions.values().map(|s| s.slot).collect();
    let slot = roster_entry
        .as_ref()
        .map(|r| r.preferred_slot)
        .filter(|&s| (s as usize) < g.max_clients && !used_slots.contains(&s))
        .or_else(|| slot_hint.filter(|&s| (s as usize) < g.max_clients && !used_slots.contains(&s) && !reserved_by_others.contains(&s)))
        .or_else(|| (0..g.max_clients as u8).find(|s| !used_slots.contains(s) && !reserved_by_others.contains(s)))
        .or_else(|| (0..g.max_clients as u8).find(|s| !used_slots.contains(s)))?;
    let hub_mode = g.max_clients > 1;
    if let Some(ks) = kill_stream {
        g.kill_streams.insert(client_id.clone(), ks);
    }
    g.senders.insert(client_id.clone(), cmd_tx);
    g.sessions.insert(
        client_id.clone(),
        ClientSessionInfo {
            client_id,
            slot,
            device,
            player_name: eff_name,
            peer_ip,
            screen_w,
            screen_h,
            status: None,
            status_tag: None,
            chart_ready: false,
            connected_at_ms: mono_ms(),
            perfect: 0,
            good: 0,
            bad: 0,
            miss: 0,
            combo: 0,
            max_combo: 0,
            live_acc: 100.0,
            live_score: 0,
            base_total_score: saved_base,
            total_score: saved_base,
            rtt_ms: None,
            team: eff_team,
            online: true,
            conn_seq,
        },
    );
    if g.sessions.len() == 1 {
        g.active_slot = slot;
    }
    Some((slot, hub_mode))
}

pub fn set_hub_client_name(client_id: &str, name: String) {
    let clean = name.trim().to_string();
    let mut updated: Option<(u8, u8)> = None;
    if let Ok(mut g) = hub_registry().lock() {
        if let Some(s) = g.sessions.get_mut(client_id) {
            s.player_name = clean.clone();
            updated = Some((s.slot, s.team));
        }
    }
    if let Some((slot, team)) = updated {
        crate::tournament::upsert_roster_binding(client_id, clean, slot, team);
        hub_broadcast_tournament_sync();
    } else if let Some(r) = crate::tournament::lookup_roster(client_id) {
        crate::tournament::upsert_roster_binding(client_id, clean, r.preferred_slot, r.team);
    }
}

pub fn cycle_hub_client_slot(client_id: &str) {
    let mut persist_list: Vec<(String, String, u8, u8)> = Vec::new();
    if let Ok(mut g) = hub_registry().lock() {
        let Some(cur_slot) = g.sessions.get(client_id).map(|s| s.slot) else {
            return;
        };
        // Allow cycling across all 16 tournament seats (A-P), dynamically sizing the wrap ring
        // so small lobbies stay brisk while >8 connected players smoothly expand up to 16.
        let cap = g.sessions.len().max(8).min(g.max_clients).clamp(1, 16) as u8;
        let next_slot = (cur_slot + 1) % cap;
        let other_cid = g
            .sessions
            .iter()
            .find(|(cid, s)| cid.as_str() != client_id && s.slot == next_slot)
            .map(|(cid, _)| cid.clone());
        if let Some(other) = other_cid {
            if let Some(os) = g.sessions.get_mut(&other) {
                os.slot = cur_slot;
                if crate::tournament::lookup_roster(&other).is_some() {
                    persist_list.push((other, os.player_name.clone(), os.slot, os.team));
                }
            }
        }
        if let Some(me) = g.sessions.get_mut(client_id) {
            me.slot = next_slot;
            persist_list.push((client_id.to_string(), me.player_name.clone(), me.slot, me.team));
        }
        if g.active_slot == cur_slot {
            g.active_slot = next_slot;
        }
    }
    for (cid, name, slot, team) in persist_list {
        crate::tournament::upsert_roster_binding(&cid, name, slot, team);
    }
    hub_broadcast_tournament_sync();
}

pub fn cycle_hub_client_team(client_id: &str) {
    let mut updated: Option<(String, u8, u8)> = None;
    if let Ok(mut g) = hub_registry().lock() {
        if let Some(s) = g.sessions.get_mut(client_id) {
            s.team = (s.team + 1) % 3;
            updated = Some((s.player_name.clone(), s.slot, s.team));
        }
    }
    if let Some((name, slot, team)) = updated {
        crate::tournament::upsert_roster_binding(client_id, name, slot, team);
        hub_broadcast_tournament_sync();
    }
}

/// Resolves the 1, 2, or 4 player slots to render on PLG according to `TournamentViewMode`.
pub fn resolve_tournament_view_slots() -> (crate::tournament::TournamentViewMode, Vec<u8>) {
    let mode = crate::tournament::get_view_mode();
    let clients = list_hub_clients();
    let active = get_active_hub_slot();
    match mode {
        crate::tournament::TournamentViewMode::Single => (mode, vec![active]),
        crate::tournament::TournamentViewMode::Dual => {
            let (cfg_l, cfg_r) = crate::tournament::get_dual_slots();
            let has_l = clients.iter().any(|c| c.slot == cfg_l);
            let has_r = clients.iter().any(|c| c.slot == cfg_r && c.slot != cfg_l);
            if has_l && has_r {
                (mode, vec![cfg_l, cfg_r])
            } else {
                // Auto-pick first Red vs first Blue, else first 2 connected slots!
                let red = clients.iter().find(|c| c.team == 1).map(|c| c.slot);
                let blue = clients
                    .iter()
                    .find(|c| c.team == 2 && Some(c.slot) != red)
                    .map(|c| c.slot);
                if let (Some(l), Some(r)) = (red, blue) {
                    (mode, vec![l, r])
                } else if clients.len() >= 2 {
                    (mode, vec![clients[0].slot, clients[1].slot])
                } else {
                    (crate::tournament::TournamentViewMode::Single, vec![active])
                }
            }
        }
        crate::tournament::TournamentViewMode::Quad => {
            if clients.len() >= 2 {
                let slots: Vec<u8> = clients.iter().take(4).map(|c| c.slot).collect();
                (mode, slots)
            } else {
                (crate::tournament::TournamentViewMode::Single, vec![active])
            }
        }
    }
}

pub(super) fn hub_unregister_client(client_id: &str, conn_seq: u64, preserve_for_round: bool) -> bool {
    if let Ok(mut g) = hub_registry().lock() {
        let matches_seq = g
            .sessions
            .get(client_id)
            .is_some_and(|s| s.conn_seq == conn_seq);
        if !matches_seq {
            return false;
        }
        g.senders.remove(client_id);
        g.kill_streams.remove(client_id);
        if preserve_for_round {
            if let Some(s) = g.sessions.get_mut(client_id) {
                s.online = false;
                s.status = Some("重连中".to_string());
            }
            return true;
        }
        g.sessions.remove(client_id);
        if !g.sessions.values().any(|s| s.slot == g.active_slot) {
            if let Some(first) = g.sessions.values().min_by_key(|s| s.slot) {
                g.active_slot = first.slot;
            } else {
                g.active_slot = 0;
            }
        }
        return true;
    }
    false
}

pub(super) fn hub_update_client(client_id: &str, f: impl FnOnce(&mut ClientSessionInfo)) {
    if let Ok(mut g) = hub_registry().lock() {
        if let Some(s) = g.sessions.get_mut(client_id) {
            f(s);
        }
    }
}

pub fn mono_ms() -> u64 {
    MONO_EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn is_sync_start_ready() -> bool {
    let target = SYNC_START_LOCAL_MS.load(Ordering::SeqCst);
    target > 0 && mono_ms() >= target
}

pub fn sync_start_remaining_ms() -> Option<u64> {
    let target = SYNC_START_LOCAL_MS.load(Ordering::SeqCst);
    if target == 0 {
        return None;
    }
    let now = mono_ms();
    Some(target.saturating_sub(now))
}

/// Authoritative host playback clock for Tournament Mode (`mono_ms - (target_host_ms + delay)`),
/// where `delay = max_global_rtt_ms * 2 + 50ms`.
/// Returns:
/// - `None` if no synchronized tournament start has been issued yet
/// - `Some(None)` while waiting before the delayed start moment
/// - `Some(Some(t_sec))` once the unified delayed timeline is running
pub fn tournament_host_clock_sec() -> Option<Option<f64>> {
    let target = SYNC_START_LOCAL_MS.load(Ordering::SeqCst);
    if target == 0 {
        return None;
    }
    if HOST_TOURNAMENT_PAUSED.load(Ordering::Relaxed) {
        let elapsed_ms = HOST_TOURNAMENT_PAUSED_ELAPSED_MS.load(Ordering::Relaxed);
        return if elapsed_ms < 0 {
            Some(None)
        } else {
            Some(Some(elapsed_ms as f64 / 1000.0))
        };
    }
    // Use strictly locked `HOST_TOURNAMENT_DELAY_MS` during active gameplay!
    let delay_ms = HOST_TOURNAMENT_DELAY_MS.load(Ordering::Relaxed).max(50);
    let start_ms = target.saturating_add(delay_ms);
    let acc_pause = HOST_TOURNAMENT_PAUSED_ACC_MS.load(Ordering::Relaxed);
    let adj_now = mono_ms().saturating_sub(acc_pause);
    if adj_now < start_ms {
        Some(None)
    } else {
        Some(Some((adj_now - start_ms) as f64 / 1000.0))
    }
}

#[cfg(windows)]
pub fn read_text_from_clipboard() -> Option<String> {
    use std::ffi::c_void;
    const CF_UNICODETEXT: u32 = 13;
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
    }
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut res = None;
        if !h.is_null() {
            let ptr = GlobalLock(h) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                res = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        res
    }
}

#[cfg(not(windows))]
pub fn read_text_from_clipboard() -> Option<String> {
    let ctx = unsafe { macroquad::window::get_internal_gl() }.quad_context;
    ctx.clipboard_get()
}

#[cfg(windows)]
pub fn copy_text_to_clipboard(text: &str) {
    use std::ffi::c_void;
    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) != 0 {
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if !hmem.is_null() {
                let ptr = GlobalLock(hmem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    GlobalUnlock(hmem);
                    SetClipboardData(CF_UNICODETEXT, hmem);
                }
            }
            CloseClipboard();
        }
    }
}

#[cfg(not(windows))]
pub fn copy_text_to_clipboard(text: &str) {
    let ctx = unsafe { macroquad::window::get_internal_gl() }.quad_context;
    ctx.clipboard_set(text);
}

pub const VCAM_UDP_URL: &str = "udp://127.0.0.1:29490?fifo_size=5000000&overrun_nonfatal=1";
pub const TAP_STREAM_UDP_URL: &str = "udp://127.0.0.1:29491?fifo_size=5000000&overrun_nonfatal=1";

#[derive(Clone, Debug)]
pub struct VirtualCamConfig {
    pub enabled: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for VirtualCamConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            width: 1536,
            height: 880,
            fps: 30,
        }
    }
}

pub(super) static VIRTUAL_CAM_CFG: OnceCell<Mutex<VirtualCamConfig>> = OnceCell::new();

pub fn get_virtual_cam_config() -> VirtualCamConfig {
    VIRTUAL_CAM_CFG
        .get_or_init(|| Mutex::new(VirtualCamConfig::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn update_virtual_cam_config(f: impl FnOnce(&mut VirtualCamConfig)) {
    let cell = VIRTUAL_CAM_CFG.get_or_init(|| Mutex::new(VirtualCamConfig::default()));
    if let Ok(mut g) = cell.lock() {
        f(&mut g);
    }
}

pub(super) fn set_peer_status(status: Option<String>) {
    let cell = PEER_STATUS.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = status;
    }
}

pub(super) fn set_peer_status_tag(tag: Option<String>) {
    let cell = PEER_STATUS_TAG.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = tag;
    }
}

pub fn get_peer_status() -> Option<String> {
    PEER_STATUS
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn get_peer_status_tag() -> Option<String> {
    PEER_STATUS_TAG
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub(super) fn set_preview_cover_path(path: Option<PathBuf>) {
    let bytes_opt = if !is_remote_studio_subscriber() {
        path.as_ref().and_then(|p| std::fs::read(p).ok())
    } else {
        None
    };
    let cell = PREVIEW_COVER_PATH.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = path;
    }
    let next_ver = PREVIEW_COVER_VER.fetch_add(1, Ordering::SeqCst) + 1;
    if !is_remote_studio_subscriber() {
        emit_studio_bus_event(StudioBusEvent::PreviewCoverBytes {
            ver: next_ver,
            bytes: bytes_opt,
        });
    }
}

pub fn get_preview_cover_path() -> Option<PathBuf> {
    PREVIEW_COVER_PATH
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn get_preview_cover_ver() -> u64 {
    PREVIEW_COVER_VER.load(Ordering::Relaxed)
}

pub fn reset_barrier() {
    TABLET_CHART_READY.store(false, Ordering::SeqCst);
    PC_CHART_READY.store(false, Ordering::SeqCst);
    HOST_SEND_READY.store(false, Ordering::SeqCst);
    SYNC_START_LOCAL_MS.store(0, Ordering::SeqCst);
    TIME_SYNC_REQUESTED.store(false, Ordering::SeqCst);
}

pub fn notify_tablet_chart_ready() {
    if !sender_enabled() {
        return;
    }
    TABLET_CHART_READY.store(true, Ordering::SeqCst);
    global_sender().set_chart_ready_and_enqueue();
}

pub fn host_audio_offload() -> bool {
    HOST_AUDIO_OFFLOAD.load(Ordering::Relaxed)
}

pub fn host_shader_enabled() -> bool {
    HOST_ENABLE_SHADER.load(Ordering::Relaxed)
}

pub fn toggle_host_shader_enabled() -> bool {
    let next = !HOST_ENABLE_SHADER.load(Ordering::SeqCst);
    HOST_ENABLE_SHADER.store(next, Ordering::SeqCst);
    next
}

/// 0 = 跟随客户端, 1 = PhiLive A, 2 = PhiLive B
pub fn host_respack_mode() -> u8 {
    HOST_RESPACK_MODE.load(Ordering::Relaxed) % 3
}

pub fn host_respack_mode_label(mode: u8) -> &'static str {
    match mode % 3 {
        1 => "PhiLive A",
        2 => "PhiLive B",
        _ => "跟随客户端",
    }
}

pub fn cycle_host_respack_mode() -> u8 {
    let next = (HOST_RESPACK_MODE.load(Ordering::SeqCst) + 1) % 3;
    HOST_RESPACK_MODE.store(next, Ordering::SeqCst);
    next
}

pub fn toggle_host_audio_offload() -> bool {
    let next = !HOST_AUDIO_OFFLOAD.load(Ordering::SeqCst);
    HOST_AUDIO_OFFLOAD.store(next, Ordering::SeqCst);
    HOST_SEND_OFFLOAD.store(true, Ordering::SeqCst);
    next
}

/// True on tablet ONLY when actively connected to PC host and audio offload is enabled.
pub fn tablet_audio_offload_active() -> bool {
    sender_enabled() && get_connected_peer().is_some() && TABLET_AUDIO_OFFLOAD.load(Ordering::Relaxed)
}

pub(super) static LOCAL_SCREEN_SIZE: AtomicU64 = AtomicU64::new(0);
pub(super) static PEER_SCREEN_SIZE: AtomicU64 = AtomicU64::new(0);

pub fn set_local_screen_size(w: u32, h: u32) {
    if w >= 320 && h >= 240 {
        LOCAL_SCREEN_SIZE.store(((w as u64) << 32) | (h as u64), Ordering::Relaxed);
    }
}

pub fn get_local_screen_size() -> (u32, u32) {
    let packed = LOCAL_SCREEN_SIZE.load(Ordering::Relaxed);
    ((packed >> 32) as u32, (packed & 0xffff_ffff) as u32)
}

pub(super) fn set_peer_screen_size(w: u32, h: u32) {
    if w >= 320 && h >= 240 {
        PEER_SCREEN_SIZE.store(((w as u64) << 32) | (h as u64), Ordering::Relaxed);
    }
}

pub fn get_peer_screen_size() -> (u32, u32) {
    let packed = PEER_SCREEN_SIZE.load(Ordering::Relaxed);
    let w = (packed >> 32) as u32;
    let h = (packed & 0xffff_ffff) as u32;
    if w >= 320 && h >= 240 {
        (w, h)
    } else {
        (1920, 1080)
    }
}

pub fn is_pc_chart_ready() -> bool {
    PC_CHART_READY.load(Ordering::SeqCst)
}

pub fn notify_pc_chart_ready() {
    if !receiver_enabled() {
        return;
    }
    PC_CHART_READY.store(true, Ordering::SeqCst);
    HOST_SEND_READY.store(true, Ordering::SeqCst);
}

pub fn is_tablet_chart_ready() -> bool {
    TABLET_CHART_READY.load(Ordering::SeqCst)
}

pub fn send_ending_action(action: u8) {
    if !sender_enabled() {
        return;
    }
    global_sender().enqueue_control(ClientMsg::EndingAction { action }, false);
}

pub fn take_ending_action() -> Option<u8> {
    let v = ENDING_ACTION.swap(0, Ordering::SeqCst);
    if v == 0 {
        None
    } else {
        Some(v)
    }
}

pub fn send_chart_preview(
    name: &str,
    composer: &str,
    charter: &str,
    illustrator: &str,
    level: &str,
    difficulty: Option<f32>,
    id: Option<i32>,
) {
    if !sender_enabled() {
        return;
    }
    // Clear LAST_SENT_STATUS so leaving SongScene back to LibraryPage always re-sends "正在选取谱面"!
    if let Some(cell) = LAST_SENT_STATUS.get() {
        if let Ok(mut g) = cell.lock() {
            g.clear();
        }
    }
    global_sender().enqueue_control(
        ClientMsg::ChartPreview {
            name: name.to_string(),
            composer: composer.to_string(),
            charter: charter.to_string(),
            illustrator: illustrator.to_string(),
            level: level.to_string(),
            difficulty,
            id,
        },
        true,
    );
}

pub fn get_peer_chart_preview() -> Option<PeerChartPreview> {
    PEER_CHART_PREVIEW
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub(super) fn set_peer_chart_preview(preview: Option<PeerChartPreview>) {
    if let Ok(mut g) = PEER_CHART_PREVIEW.get_or_init(|| Mutex::new(None)).lock() {
        *g = preview;
    }
}

pub fn send_chart_preview_cover(jpeg: Vec<u8>) {
    if !sender_enabled() || jpeg.is_empty() {
        return;
    }
    use base64::Engine as _;
    let jpeg_b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
    global_sender().enqueue_control(ClientMsg::ChartPreviewCover { jpeg_b64 }, true);
}

pub fn send_status(status: impl Into<String>) {
    if !sender_enabled() {
        return;
    }
    let s = status.into();
    let cell = LAST_SENT_STATUS.get_or_init(|| Mutex::new(String::new()));
    if let Ok(mut g) = cell.lock() {
        if *g == s {
            return;
        }
        *g = s.clone();
    }
    global_sender().enqueue_control(ClientMsg::StatusUpdate { status: s }, true);
}

pub(crate) fn push_toast(msg: impl Into<String>, kind: ToastKind) {
    let m = msg.into();
    let q = TOAST_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut guard) = q.lock() {
        guard.push_back((m.clone(), kind.clone()));
    }
    if !is_remote_studio_subscriber() && receiver_enabled() {
        emit_studio_bus_event(StudioBusEvent::DirectorToast { msg: m, kind });
    }
}

pub fn drain_director_toasts() -> Vec<(String, ToastKind)> {
    let Some(q) = TOAST_QUEUE.get() else {
        return Vec::new();
    };
    let Ok(mut guard) = q.lock() else {
        return Vec::new();
    };
    guard.drain(..).collect()
}

pub fn poll_global_toasts() {
    if receiver_enabled() {
        return;
    }
    let Some(q) = TOAST_QUEUE.get() else {
        return;
    };
    let Ok(mut guard) = q.lock() else {
        return;
    };
    while let Some((msg, kind)) = guard.pop_front() {
        let builder = show_message(msg).duration(3.2);
        match kind {
            ToastKind::Info => {
                let _ = builder;
            }
            ToastKind::Ok => {
                let _ = builder.ok();
            }
            ToastKind::Warn => {
                let _ = builder.warn();
            }
        }
    }
}

pub(super) fn set_connected_peer(peer: Option<String>) {
    let disconnected = peer.is_none();
    let cell = CONNECTED_PEER.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cell.lock() {
        *guard = peer;
    }
    if disconnected {
        set_peer_chart_preview(None);
    }
}

pub fn get_connected_peer() -> Option<String> {
    CONNECTED_PEER
        .get()
        .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
}

pub fn set_in_game_scene(in_game: bool) {
    IN_GAME_SCENE.store(in_game, Ordering::Relaxed);
}

pub fn is_in_game_scene() -> bool {
    IN_GAME_SCENE.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StudioNodeRole {
    /// Combined single-process host (`PLS` + `PLR` + `PLD` in one process, or tests)
    Monolithic = 0,
    /// `PLS`: Headless hub server owning client sockets, tournament state, queue/danmaku, WebLive, and StudioBus
    Server = 1,
    /// `PLR`: `2x SSAA` `3072x2160` broadcast renderer + audio output + Spout2/Syphon/Window
    Renderer = 2,
    /// `PLD`: `1x SSAA` director console with embedded half-pixel `1x SSAA` preview (audio muted by default)
    Dashboard = 3,
    /// `PLC`: Client mode (disables host receiver even when `prpr/server` feature is compiled in)
    Client = 4,
}

pub(super) static STUDIO_NODE_ROLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new({
    #[cfg(all(feature = "client", not(feature = "server")))]
    {
        4
    }
    #[cfg(not(all(feature = "client", not(feature = "server"))))]
    {
        0
    }
});
pub(super) static PLD_MONITOR_AUDIO_ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_studio_node_role(role: StudioNodeRole) {
    STUDIO_NODE_ROLE.store(role as u8, Ordering::SeqCst);
}

pub fn studio_node_role() -> StudioNodeRole {
    match STUDIO_NODE_ROLE.load(Ordering::Relaxed) {
        1 => StudioNodeRole::Server,
        2 => StudioNodeRole::Renderer,
        3 => StudioNodeRole::Dashboard,
        4 => StudioNodeRole::Client,
        _ => StudioNodeRole::Monolithic,
    }
}

pub fn sender_enabled() -> bool {
    #[cfg(feature = "client")]
    {
        studio_node_role() == StudioNodeRole::Client
            || !cfg!(feature = "server")
    }
    #[cfg(not(feature = "client"))]
    {
        false
    }
}

pub fn receiver_enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        true
    }
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    {
        studio_node_role() != StudioNodeRole::Client
    }
    #[cfg(all(not(target_arch = "wasm32"), not(feature = "server")))]
    {
        false
    }
}

pub fn is_remote_studio_subscriber() -> bool {
    matches!(studio_node_role(), StudioNodeRole::Renderer | StudioNodeRole::Dashboard)
}

pub fn pld_monitor_audio_enabled() -> bool {
    PLD_MONITOR_AUDIO_ENABLED.load(Ordering::Relaxed)
}

pub fn toggle_pld_monitor_audio() -> bool {
    let next = !PLD_MONITOR_AUDIO_ENABLED.load(Ordering::SeqCst);
    PLD_MONITOR_AUDIO_ENABLED.store(next, Ordering::SeqCst);
    next
}

pub fn ensure_started() {
    if receiver_enabled() {
        if !is_remote_studio_subscriber() {
            init_receiver();
        } else {
            let _ = RECEIVER_SHARED.get_or_init(|| Mutex::new(ReceiverShared::default()));
        }
    } else if sender_enabled() {
        let _ = global_sender();
    }
}

// ==================== HOST AUDIO PREFS & CUSTOM CPAL BACKEND ====================

#[derive(Clone, Serialize, Deserialize)]
pub struct HostAudioPrefs {
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub output_device: Option<String>,
}

impl Default for HostAudioPrefs {
    fn default() -> Self {
        Self {
            music_volume: 1.0,
            sfx_volume: 0.8,
            output_device: None,
        }
    }
}

pub(super) static HOST_AUDIO_PREFS: OnceCell<Mutex<HostAudioPrefs>> = OnceCell::new();

pub(super) fn host_audio_prefs_path() -> PathBuf {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32")))]
    let p = crate::embedded_assets::desktop_app_dir("server").join("cache");
    #[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos", target_arch = "wasm32"))]
    let p = PathBuf::from("cache");
    let _ = std::fs::create_dir_all(&p);
    p.join("mirror_host_audio.json")
}

pub(super) fn get_host_audio_prefs_lock() -> &'static Mutex<HostAudioPrefs> {
    HOST_AUDIO_PREFS.get_or_init(|| {
        let loaded = std::fs::read_to_string(host_audio_prefs_path())
            .ok()
            .and_then(|s| serde_json::from_str::<HostAudioPrefs>(&s).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

pub fn get_host_audio_prefs() -> HostAudioPrefs {
    get_host_audio_prefs_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub(super) fn update_host_audio_prefs(f: impl FnOnce(&mut HostAudioPrefs)) {
    if let Ok(mut g) = get_host_audio_prefs_lock().lock() {
        f(&mut g);
        if let Ok(json) = serde_json::to_string_pretty(&*g) {
            let _ = std::fs::write(host_audio_prefs_path(), json);
        }
    }
}

pub fn set_host_audio_prefs(f: impl FnOnce(&mut HostAudioPrefs)) {
    update_host_audio_prefs(f);
}

pub fn get_local_lan_ip() -> String {
    if is_remote_studio_subscriber() {
        if let Some(ip) = REMOTE_STUDIO_LAN_IP
            .get()
            .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
        {
            return ip;
        }
    }
    local_lan_ip()
}

pub fn get_valid_lan_ips() -> Vec<(String, String)> {
    if is_remote_studio_subscriber() {
        if let Some(ips) = REMOTE_STUDIO_VALID_IPS
            .get()
            .and_then(|c| c.lock().ok().and_then(|g| g.clone()))
        {
            return ips;
        }
    }
    list_valid_lan_ips()
}

#[cfg(any(target_os = "android", target_env = "ohos", target_arch = "wasm32"))]
pub fn list_output_audio_devices() -> Vec<String> {
    Vec::new()
}

#[cfg(not(any(target_os = "android", target_env = "ohos", target_arch = "wasm32")))]
#[allow(deprecated)]
pub fn list_output_audio_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

#[cfg(not(any(target_os = "android", target_env = "ohos", target_arch = "wasm32")))]
pub fn create_host_audio_manager(config: &Config) -> Result<sasa::AudioManager> {
    use sasa::backend::cpal::*;
    let prefs = get_host_audio_prefs();
    sasa::AudioManager::new(CpalBackend::new(CpalSettings {
        preferred_sample_rate: config.preferred_sample_rate,
        buffer_size: config.audio_buffer_size,
        device_name: prefs.output_device,
    }))
}

