//! RePhi v3 binary codec, legacy migration, saving, inspection, and chart loading.

#[allow(unused_imports)]
use super::*;

pub(super) const REPHI_MAGIC: &[u8; 4] = b"RPHI";
pub(super) const REPHI_V3: u8 = 3;
pub(super) const REPHI_COMP_ZSTD9: u8 = 9;
pub(super) const REPHI_MAX_EXIF_LEN: usize = 64 * 1024;
pub(super) const REPHI_MAX_PAYLOAD_COMP: usize = 32 * 1024 * 1024;
pub(super) const REPHI_MAX_PAYLOAD_RAW: usize = 64 * 1024 * 1024;
pub(super) const REPHI_MAX_RECORDS: usize = 2_000_000;

pub(super) fn write_hash_bytes(out: &mut Vec<u8>, chart_hash: &str) -> u8 {
    let trimmed = chart_hash.trim();
    if !trimmed.is_empty() && trimmed.len() % 2 == 0 && trimmed.len() <= 510 {
        if let Ok(raw) = hex::decode(trimmed) {
            if raw.len() <= u8::MAX as usize {
                out.push(raw.len() as u8);
                out.extend_from_slice(&raw);
                return 1; // bit0: raw hex bytes
            }
        }
    }
    let bytes = trimmed.as_bytes();
    let len = bytes.len().min(u8::MAX as usize);
    out.push(len as u8);
    out.extend_from_slice(&bytes[..len]);
    0
}

pub(super) fn read_hash_bytes(buf: &[u8], off: &mut usize, is_hex_bytes: bool) -> Result<String> {
    let len = read_u8(buf, off)? as usize;
    if *off + len > buf.len() {
        anyhow::bail!("unexpected EOF reading hash bytes");
    }
    let slice = &buf[*off..*off + len];
    *off += len;
    if is_hex_bytes {
        Ok(hex::encode(slice))
    } else {
        Ok(String::from_utf8_lossy(slice).into_owned())
    }
}

pub(super) fn encode_opt_bool_2bit(v: Option<bool>) -> u32 {
    match v {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }
}

pub(super) fn decode_opt_bool_2bit(bits: u32) -> Option<bool> {
    match bits & 0b11 {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

#[inline]
pub(super) fn quantize_coord(v: f32) -> i16 {
    if !v.is_finite() {
        return 0;
    }
    (v * 10_000.0).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

#[inline]
pub(super) fn dequantize_coord(q: i16) -> f32 {
    q as f32 / 10_000.0
}

#[inline]
pub(super) fn time_to_01ms(t: f64) -> i64 {
    if !t.is_finite() {
        return 0;
    }
    (t * 10_000.0).round() as i64
}

pub(super) fn write_uvarint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

pub(super) fn write_svarint(out: &mut Vec<u8>, v: i64) {
    let zz = ((v << 1) ^ (v >> 63)) as u64;
    write_uvarint(out, zz);
}

pub(super) fn read_uvarint(buf: &[u8], off: &mut usize) -> Result<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        if *off >= buf.len() {
            anyhow::bail!("unexpected EOF reading uvarint");
        }
        let b = buf[*off];
        *off += 1;
        val |= ((b & 0x7f) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
        shift += 7;
    }
    anyhow::bail!("uvarint overflow");
}

pub(super) fn read_svarint(buf: &[u8], off: &mut usize) -> Result<i64> {
    let zz = read_uvarint(buf, off)?;
    Ok(((zz >> 1) as i64) ^ (-((zz & 1) as i64)))
}

pub(super) fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(u16::MAX as usize);
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&bytes[..len]);
}

pub(super) fn read_str(buf: &[u8], off: &mut usize) -> Result<String> {
    if *off + 2 > buf.len() {
        anyhow::bail!("unexpected EOF reading string len");
    }
    let len = u16::from_le_bytes(buf[*off..*off + 2].try_into().unwrap()) as usize;
    *off += 2;
    if *off + len > buf.len() {
        anyhow::bail!("unexpected EOF reading string body");
    }
    let s = String::from_utf8_lossy(&buf[*off..*off + len]).into_owned();
    *off += len;
    Ok(s)
}

pub(super) fn read_u8(buf: &[u8], off: &mut usize) -> Result<u8> {
    if *off >= buf.len() {
        anyhow::bail!("unexpected EOF reading u8");
    }
    let v = buf[*off];
    *off += 1;
    Ok(v)
}

pub(super) fn read_i16(buf: &[u8], off: &mut usize) -> Result<i16> {
    if *off + 2 > buf.len() {
        anyhow::bail!("unexpected EOF reading i16");
    }
    let v = i16::from_le_bytes(buf[*off..*off + 2].try_into().unwrap());
    *off += 2;
    Ok(v)
}

pub(super) fn read_u32(buf: &[u8], off: &mut usize) -> Result<u32> {
    if *off + 4 > buf.len() {
        anyhow::bail!("unexpected EOF reading u32");
    }
    let v = u32::from_le_bytes(buf[*off..*off + 4].try_into().unwrap());
    *off += 4;
    Ok(v)
}

pub(super) fn read_i32(buf: &[u8], off: &mut usize) -> Result<i32> {
    if *off + 4 > buf.len() {
        anyhow::bail!("unexpected EOF reading i32");
    }
    let v = i32::from_le_bytes(buf[*off..*off + 4].try_into().unwrap());
    *off += 4;
    Ok(v)
}

pub(super) fn read_i64(buf: &[u8], off: &mut usize) -> Result<i64> {
    if *off + 8 > buf.len() {
        anyhow::bail!("unexpected EOF reading i64");
    }
    let v = i64::from_le_bytes(buf[*off..*off + 8].try_into().unwrap());
    *off += 8;
    Ok(v)
}

pub(super) fn read_f32(buf: &[u8], off: &mut usize) -> Result<f32> {
    if *off + 4 > buf.len() {
        anyhow::bail!("unexpected EOF reading f32");
    }
    let v = f32::from_le_bytes(buf[*off..*off + 4].try_into().unwrap());
    *off += 4;
    Ok(v)
}

pub(super) const EXIF_FLAG_DEVICE_RES: u8 = 1 << 1;

/// Uncompressed EXIF-like fast-index block placed right after the 12-byte header.
/// Allows `inspect_rephi_manifest` to scan replay lists with zero Zstd decompression.
pub(super) fn encode_v3_exif(
    recorded_at_unix: i64,
    duration: f64,
    chart_hash: &str,
    info: &ChartInfo,
    summary: &RephiStats,
    device_width: u32,
    device_height: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(136);
    out.extend_from_slice(&recorded_at_unix.to_le_bytes());
    let dur_ms = if duration.is_finite() && duration > 0.0 {
        (duration * 1000.0).round().min(u32::MAX as f64) as u32
    } else {
        0
    };
    out.extend_from_slice(&dur_ms.to_le_bytes());
    for v in [
        summary.perfect,
        summary.good,
        summary.bad,
        summary.miss,
        summary.hold_starts,
        summary.touch_frames,
        summary.total_touches,
        summary.total_frames,
    ] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let flags_pos = out.len();
    out.push(0u8); // exif_flags placeholder
    let mut flags = write_hash_bytes(&mut out, chart_hash);
    write_str(&mut out, &info.name);
    write_str(&mut out, &info.level);
    if device_width > 0 && device_height > 0 {
        flags |= EXIF_FLAG_DEVICE_RES;
        out.extend_from_slice(&device_width.to_le_bytes());
        out.extend_from_slice(&device_height.to_le_bytes());
    }
    out[flags_pos] = flags;
    out
}

pub(super) fn decode_v3_exif(buf: &[u8]) -> Result<RephiManifest> {
    let mut off = 0usize;
    let recorded_at_unix = read_i64(buf, &mut off)?;
    let duration = read_u32(buf, &mut off)? as f64 / 1000.0;
    let summary = RephiStats {
        perfect: read_u32(buf, &mut off)?,
        good: read_u32(buf, &mut off)?,
        bad: read_u32(buf, &mut off)?,
        miss: read_u32(buf, &mut off)?,
        hold_starts: read_u32(buf, &mut off)?,
        touch_frames: read_u32(buf, &mut off)?,
        total_touches: read_u32(buf, &mut off)?,
        total_frames: read_u32(buf, &mut off)?,
    };
    let exif_flags = read_u8(buf, &mut off)?;
    let chart_hash = read_hash_bytes(buf, &mut off, (exif_flags & 1) != 0)?;
    let chart_name = read_str(buf, &mut off)?;
    let chart_level = read_str(buf, &mut off)?;
    let (device_width, device_height) = if (exif_flags & EXIF_FLAG_DEVICE_RES) != 0 && off + 8 <= buf.len() {
        (read_u32(buf, &mut off)?, read_u32(buf, &mut off)?)
    } else {
        (0, 0)
    };

    #[cfg(not(target_arch = "wasm32"))]
    let recorded_at = DateTime::<Utc>::from_timestamp(recorded_at_unix, 0)
        .map(|dt| dt.with_timezone(&Local).to_rfc3339())
        .unwrap_or_default();
    #[cfg(target_arch = "wasm32")]
    let recorded_at = recorded_at_unix.to_string();

    let mut info = ChartInfo::default();
    info.name = chart_name.clone();
    info.level = chart_level;

    Ok(RephiManifest {
        version: REPHI_V3 as u32,
        chart_hash,
        chart_name,
        recorded_at,
        info,
        config: Config::default(),
        duration,
        device_width,
        device_height,
        summary,
        judgements: Vec::new(),
        touches: Vec::new(),
    })
}

/// Necessary metadata + pruned replay streams packed into a single byte stream for Zstd-9.
pub(super) fn encode_v3_payload(
    info: &ChartInfo,
    config: &Config,
    judgements: &[RephiJudgeRecord],
    touches: &[RephiTouchFrame],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(judgements.len() * 8 + touches.len() * 10 + 128);

    // Pack all bitwise options into a single u32 (1 bit per bool, 2 bits per enum/Option<bool>, 9 bits for Mods)
    let mut bits: u32 = 0;
    if config.double_hint {
        bits |= 1 << 0;
    }
    if config.particle {
        bits |= 1 << 1;
    }
    if config.ap_fc_indicator {
        bits |= 1 << 2;
    }
    if config.show_acc {
        bits |= 1 << 3;
    }
    if config.disable_effect {
        bits |= 1 << 4;
    }
    if config.aspect_ratio.is_some() {
        bits |= 1 << 5;
    }
    let jm: u32 = match config.judge_mode {
        JudgeMode::Default => 0,
        JudgeMode::Enhanced => 1,
        JudgeMode::Challenge => 2,
    };
    bits |= (jm & 0b11) << 6;
    if info.hold_partial_cover {
        bits |= 1 << 8;
    }
    if info.note_uniform_scale {
        bits |= 1 << 9;
    }
    if info.force_aspect_ratio {
        bits |= 1 << 10;
    }
    bits |= encode_opt_bool_2bit(info.use_rpe_170_speed) << 11;
    bits |= encode_opt_bool_2bit(info.use_attach_ui_fix) << 13;
    if info.id.is_some() {
        bits |= 1 << 15;
    }
    if info.format.is_some() {
        bits |= 1 << 16;
    }
    bits |= ((config.mods.bits() as u32) & 0x1ff) << 17;

    out.extend_from_slice(&bits.to_le_bytes());

    if let Some(id) = info.id {
        out.extend_from_slice(&id.to_le_bytes());
    }
    if let Some(ref fmt) = info.format {
        let f_byte: u8 = match fmt {
            ChartFormat::Rpe => 0,
            ChartFormat::Pec => 1,
            ChartFormat::Pgr => 2,
            ChartFormat::Pbc => 3,
        };
        out.push(f_byte);
    }
    out.extend_from_slice(&info.difficulty.to_le_bytes());
    out.extend_from_slice(&info.aspect_ratio.to_le_bytes());
    out.extend_from_slice(&info.background_dim.to_le_bytes());
    out.extend_from_slice(&info.line_length.to_le_bytes());
    out.extend_from_slice(&info.offset.to_le_bytes());
    write_str(&mut out, &info.charter);
    write_str(&mut out, &info.composer);
    write_str(&mut out, &info.illustrator);
    write_str(&mut out, &config.player_name);
    out.extend_from_slice(&config.player_rks.to_le_bytes());
    out.extend_from_slice(&config.speed.to_le_bytes());
    out.extend_from_slice(&config.note_scale.to_le_bytes());
    if let Some(ar) = config.aspect_ratio {
        out.extend_from_slice(&ar.to_le_bytes());
    }

    // Judgements stream
    write_uvarint(&mut out, judgements.len() as u64);
    let mut prev_t: i64 = 0;
    for jr in judgements {
        match *jr {
            RephiJudgeRecord::HoldStart {
                time,
                line_id,
                note_id,
                perfect,
            } => {
                let t = time_to_01ms(time);
                write_svarint(&mut out, t.saturating_sub(prev_t));
                prev_t = t;
                out.push(if perfect { 1 } else { 0 });
                write_uvarint(&mut out, line_id as u64);
                write_uvarint(&mut out, note_id as u64);
            }
            RephiJudgeRecord::Judged {
                time,
                line_id,
                note_id,
                kind,
                diff,
            } => {
                let t = time_to_01ms(time);
                write_svarint(&mut out, t.saturating_sub(prev_t));
                prev_t = t;
                out.push(2 + kind.min(3));
                write_uvarint(&mut out, line_id as u64);
                write_uvarint(&mut out, note_id as u64);
                write_svarint(&mut out, time_to_01ms(diff));
            }
        }
    }

    // Pruned touches stream
    write_uvarint(&mut out, touches.len() as u64);
    prev_t = 0;
    for tf in touches {
        let t = time_to_01ms(tf.time);
        write_svarint(&mut out, t.saturating_sub(prev_t));
        prev_t = t;
        let count = tf.points.len().min(32) as u8;
        let hdr = count | if tf.paused { 0x80 } else { 0 };
        out.push(hdr);
        for &[x, y] in tf.points.iter().take(32) {
            out.extend_from_slice(&quantize_coord(x).to_le_bytes());
            out.extend_from_slice(&quantize_coord(y).to_le_bytes());
        }
    }

    out
}

pub(super) fn decode_v3_payload(buf: &[u8], manifest: &mut RephiManifest) -> Result<()> {
    let mut off = 0usize;
    let bits = read_u32(buf, &mut off)?;

    manifest.config.double_hint = (bits & (1 << 0)) != 0;
    manifest.config.particle = (bits & (1 << 1)) != 0;
    manifest.config.ap_fc_indicator = (bits & (1 << 2)) != 0;
    manifest.config.show_acc = (bits & (1 << 3)) != 0;
    manifest.config.disable_effect = (bits & (1 << 4)) != 0;
    let has_cfg_ar = (bits & (1 << 5)) != 0;
    manifest.config.judge_mode = match (bits >> 6) & 0b11 {
        1 => JudgeMode::Enhanced,
        2 => JudgeMode::Challenge,
        _ => JudgeMode::Default,
    };
    manifest.info.hold_partial_cover = (bits & (1 << 8)) != 0;
    manifest.info.note_uniform_scale = (bits & (1 << 9)) != 0;
    manifest.info.force_aspect_ratio = (bits & (1 << 10)) != 0;
    manifest.info.use_rpe_170_speed = decode_opt_bool_2bit(bits >> 11);
    manifest.info.use_attach_ui_fix = decode_opt_bool_2bit(bits >> 13);
    let has_chart_id = (bits & (1 << 15)) != 0;
    let has_chart_fmt = (bits & (1 << 16)) != 0;
    manifest.config.mods = Mods::from_bits_truncate(((bits >> 17) & 0x1ff) as i32);

    if has_chart_id {
        manifest.info.id = Some(read_i32(buf, &mut off)?);
    }
    if has_chart_fmt {
        manifest.info.format = match read_u8(buf, &mut off)? {
            0 => Some(ChartFormat::Rpe),
            1 => Some(ChartFormat::Pec),
            2 => Some(ChartFormat::Pgr),
            3 => Some(ChartFormat::Pbc),
            _ => None,
        };
    }
    manifest.info.difficulty = read_f32(buf, &mut off)?;
    manifest.info.aspect_ratio = read_f32(buf, &mut off)?;
    manifest.info.background_dim = read_f32(buf, &mut off)?;
    manifest.info.line_length = read_f32(buf, &mut off)?;
    manifest.info.offset = read_f32(buf, &mut off)?;
    manifest.info.charter = read_str(buf, &mut off)?;
    manifest.info.composer = read_str(buf, &mut off)?;
    manifest.info.illustrator = read_str(buf, &mut off)?;
    manifest.config.player_name = read_str(buf, &mut off)?;
    manifest.config.player_rks = read_f32(buf, &mut off)?;
    manifest.config.speed = read_f32(buf, &mut off)?;
    manifest.config.note_scale = read_f32(buf, &mut off)?;
    manifest.config.aspect_ratio = if has_cfg_ar {
        Some(read_f32(buf, &mut off)?)
    } else {
        None
    };

    let j_count = read_uvarint(buf, &mut off)? as usize;
    if j_count > REPHI_MAX_RECORDS {
        anyhow::bail!("rephi judgement count exceeds limit ({j_count})");
    }
    let mut judgements = Vec::with_capacity(j_count.min(4096));
    let mut cur_t: i64 = 0;
    for _ in 0..j_count {
        let dt = read_svarint(buf, &mut off)?;
        cur_t = cur_t.saturating_add(dt);
        let time = cur_t as f64 / 10_000.0;
        let tag = read_u8(buf, &mut off)?;
        let line_id = read_uvarint(buf, &mut off)? as u32;
        let note_id = read_uvarint(buf, &mut off)? as u32;
        match tag {
            0 | 1 => {
                judgements.push(RephiJudgeRecord::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect: tag == 1,
                });
            }
            2..=5 => {
                let diff = read_svarint(buf, &mut off)? as f64 / 10_000.0;
                judgements.push(RephiJudgeRecord::Judged {
                    time,
                    line_id,
                    note_id,
                    kind: tag - 2,
                    diff,
                });
            }
            other => anyhow::bail!("unknown rephi judgement tag {other}"),
        }
    }

    let t_count = read_uvarint(buf, &mut off)? as usize;
    if t_count > REPHI_MAX_RECORDS {
        anyhow::bail!("rephi touch frame count exceeds limit ({t_count})");
    }
    let mut touches = Vec::with_capacity(t_count.min(4096));
    cur_t = 0;
    for _ in 0..t_count {
        let dt = read_svarint(buf, &mut off)?;
        cur_t = cur_t.saturating_add(dt);
        let time = cur_t as f64 / 10_000.0;
        let hdr = read_u8(buf, &mut off)?;
        let paused = (hdr & 0x80) != 0;
        let p_count = (hdr & 0x7f).min(32) as usize;
        let mut points = Vec::with_capacity(p_count);
        for _ in 0..p_count {
            let x = dequantize_coord(read_i16(buf, &mut off)?);
            let y = dequantize_coord(read_i16(buf, &mut off)?);
            points.push([x, y]);
        }
        touches.push(RephiTouchFrame { time, paused, points });
    }

    manifest.judgements = judgements;
    manifest.touches = touches;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_v3_file(
    out_path: &Path,
    recorded_at_unix: i64,
    duration: f64,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    summary: &RephiStats,
    judgements: &[RephiJudgeRecord],
    touches: &[RephiTouchFrame],
    device_width: u32,
    device_height: u32,
) -> Result<()> {
    let exif = encode_v3_exif(
        recorded_at_unix,
        duration,
        chart_hash,
        info,
        summary,
        device_width,
        device_height,
    );
    if exif.len() > u16::MAX as usize {
        anyhow::bail!("rephi exif block too large ({} bytes)", exif.len());
    }
    let payload_raw = encode_v3_payload(info, config, judgements, touches);
    let payload_comp = zstd::bulk::compress(&payload_raw, 9).context("zstd-9 compress rephi payload")?;

    let mut file = File::create(out_path)?;
    file.write_all(REPHI_MAGIC)?;
    file.write_all(&[REPHI_V3, REPHI_COMP_ZSTD9])?;
    file.write_all(&(exif.len() as u16).to_le_bytes())?;
    file.write_all(&(payload_comp.len() as u32).to_le_bytes())?;
    file.write_all(&exif)?;
    file.write_all(&payload_comp)?;
    Ok(())
}

pub(super) fn parse_legacy_manifest_json(json_str: &str) -> Result<RephiManifest> {
    if let Ok(m) = serde_json::from_str::<RephiManifest>(json_str) {
        return Ok(m);
    }
    // Compatibility for older v1 phira-core replays where `config.mods` was serialized as a string (e.g. "" or "FLIP_X")
    let mut val: serde_json::Value = serde_json::from_str(json_str)?;
    if let Some(cfg) = val.get_mut("config").and_then(|v| v.as_object_mut()) {
        if let Some(mods_str) = cfg.get("mods").and_then(|v| v.as_str()).map(str::to_owned) {
            let mut bits = Mods::empty();
            for token in mods_str.split(|c: char| c == '|' || c == ',' || c.is_whitespace()) {
                match token.trim().to_ascii_uppercase().as_str() {
                    "AUTOPLAY" => bits.insert(Mods::AUTOPLAY),
                    "FLIP_X" => bits.insert(Mods::FLIP_X),
                    "FADE_OUT" => bits.insert(Mods::FADE_OUT),
                    "FADE_IN" => bits.insert(Mods::FADE_IN),
                    "NIGHTCORE" => bits.insert(Mods::NIGHTCORE),
                    "RAINBOW" => bits.insert(Mods::RAINBOW),
                    "NO_SHADER" => bits.insert(Mods::NO_SHADER),
                    "INSTANT_DEATH_AP" => bits.insert(Mods::INSTANT_DEATH_AP),
                    "INSTANT_DEATH_FC" => bits.insert(Mods::INSTANT_DEATH_FC),
                    _ => {}
                }
            }
            cfg.insert("mods".to_string(), serde_json::json!(bits.bits()));
        }
    }
    Ok(serde_json::from_value(val)?)
}

pub(super) fn read_v3_file(path: &Path, load_payload: bool) -> Result<Option<RephiManifest>> {
    let mut file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut hdr = [0u8; 12];
    if file.read_exact(&mut hdr).is_err() {
        return Ok(None);
    }
    if &hdr[0..4] != REPHI_MAGIC {
        return Ok(None);
    }
    let ver = hdr[4];
    if ver != REPHI_V3 {
        anyhow::bail!("unsupported binary .rephi version {ver}");
    }
    let comp = hdr[5];
    let exif_len = u16::from_le_bytes(hdr[6..8].try_into().unwrap()) as usize;
    let payload_len = u32::from_le_bytes(hdr[8..12].try_into().unwrap()) as usize;
    if exif_len > REPHI_MAX_EXIF_LEN || payload_len > REPHI_MAX_PAYLOAD_COMP {
        anyhow::bail!("binary .rephi section exceeds size limit");
    }

    // Fast path: uncompressed EXIF block read directly without touching Zstd or payload
    let mut exif_buf = vec![0u8; exif_len];
    file.read_exact(&mut exif_buf)?;
    let mut manifest = decode_v3_exif(&exif_buf)?;

    if load_payload {
        let mut payload_comp = vec![0u8; payload_len];
        file.read_exact(&mut payload_comp)?;
        let payload_raw = match comp {
            0 => payload_comp,
            1 | REPHI_COMP_ZSTD9 => zstd::bulk::decompress(&payload_comp, REPHI_MAX_PAYLOAD_RAW)
                .context("zstd decompress rephi payload")?,
            other => anyhow::bail!("unsupported rephi compression {other}"),
        };
        decode_v3_payload(&payload_raw, &mut manifest)?;
    }

    Ok(Some(manifest))
}

#[derive(Clone, Debug, Default)]
pub struct RephiMigrateReport {
    pub already_v3: bool,
    pub extracted_chart: bool,
    pub chart_dir: Option<PathBuf>,
    pub old_bytes: u64,
    pub new_bytes: u64,
}

/// Converts a legacy v1/v2 ZIP `.rephi` file in-place to v3 pure binary (`RPHI` + EXIF + Zstd-9).
/// If the legacy archive embeds `chart/` files, extracts them into `chart_cache_root/<chart_hash>/`
/// before replacing the replay archive.
pub fn migrate_rephi_file_to_v3(
    rephi_path: &Path,
    chart_cache_root: &Path,
) -> Result<RephiMigrateReport> {
    let old_bytes = std::fs::metadata(rephi_path)?.len();
    if read_v3_file(rephi_path, false)?.is_some() {
        return Ok(RephiMigrateReport {
            already_v3: true,
            extracted_chart: false,
            chart_dir: None,
            old_bytes,
            new_bytes: old_bytes,
        });
    }

    let file = File::open(rephi_path).with_context(|| format!("open {}", rephi_path.display()))?;
    let mut zip = ZipArchive::new(file)?;

    let manifest = {
        let f = zip.by_name("manifest.json").context("missing manifest.json")?;
        let mut s = String::new();
        f.take(MAX_REPHI_JSON_BYTES + 1).read_to_string(&mut s)?;
        parse_legacy_manifest_json(&s)?
    };

    // Extract embedded chart/ entries into chart_cache_root/<chart_hash>/ if present
    let mut has_embedded_chart = false;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.enclosed_name().is_some_and(|p| p.starts_with("chart")) && !entry.is_dir() {
                has_embedded_chart = true;
                break;
            }
        }
    }

    let safe_hash = sanitize_chart_hash_dir_name(&manifest.chart_hash);
    let mut extracted_chart = false;
    let mut extracted_dir = None;
    if has_embedded_chart && safe_hash != "unknown_chart" {
        let target_dir = chart_cache_root.join(&safe_hash);
        if !target_dir.join(".complete").exists() {
            std::fs::create_dir_all(&target_dir)?;
            let mut total_written = 0u64;
            for i in 0..zip.len() {
                let entry = zip.by_index(i)?;
                let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                    continue;
                };
                let Ok(rel) = enclosed.strip_prefix("chart") else {
                    continue;
                };
                if rel.as_os_str().is_empty() || entry.is_dir() {
                    continue;
                }
                let out = target_dir.join(rel);
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut dst = File::create(&out)?;
                total_written =
                    total_written.saturating_add(copy_capped(entry, &mut dst, MAX_CHART_ENTRY_BYTES)?);
                if total_written > MAX_CHART_TOTAL_BYTES {
                    anyhow::bail!("embedded chart exceeds total size limit");
                }
            }
            if !target_dir.join("info.yml").exists() {
                if let Ok(yml) = serde_yaml::to_string(&manifest.info) {
                    let _ = std::fs::write(target_dir.join("info.yml"), yml);
                }
            }
            let _ = std::fs::write(target_dir.join(".complete"), b"ok");
            extracted_chart = true;
        }
        extracted_dir = Some(target_dir);
    }

    // Read raw frames from replay.bin if present, else fall back to manifest.judgements + manifest.touches
    let mut raw_frames = Vec::new();
    if let Ok(f) = zip.by_name("replay.bin") {
        let mut buf = Vec::new();
        f.take(MAX_REPHI_BIN_BYTES + 1).read_to_end(&mut buf)?;
        let mut off = 0usize;
        while off + 4 <= buf.len() {
            let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
            off += 4;
            let Some(end) = off.checked_add(len) else {
                break;
            };
            if end > buf.len() {
                break;
            }
            raw_frames.push(buf[off..end].to_vec());
            off = end;
        }
    }
    drop(zip);

    let (duration, summary, judgements, touches) = if !raw_frames.is_empty() {
        extract_rephi_metadata_from_frames(&raw_frames)
    } else {
        (
            manifest.duration,
            manifest.summary.clone(),
            manifest.judgements.clone(),
            manifest.touches.clone(),
        )
    };

    #[cfg(not(target_arch = "wasm32"))]
    let recorded_at_unix = DateTime::parse_from_rfc3339(&manifest.recorded_at)
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|_| Utc::now().timestamp());
    #[cfg(target_arch = "wasm32")]
    let recorded_at_unix = 0i64;

    let tmp_path = rephi_path.with_extension("rephi.v3.tmp");
    write_v3_file(
        &tmp_path,
        recorded_at_unix,
        duration,
        &manifest.chart_hash,
        &manifest.info,
        &manifest.config,
        &summary,
        &judgements,
        &touches,
        manifest.device_width,
        manifest.device_height,
    )?;

    // Verify written v3 file decodes cleanly before replacing original
    let _ = inspect_rephi_manifest(&tmp_path)?;
    let _ = read_v3_file(&tmp_path, true)?.ok_or_else(|| anyhow!("v3 verify failed"))?;

    let new_bytes = std::fs::metadata(&tmp_path)?.len();
    std::fs::rename(&tmp_path, rephi_path)?;

    Ok(RephiMigrateReport {
        already_v3: false,
        extracted_chart,
        chart_dir: extracted_dir,
        old_bytes,
        new_bytes,
    })
}

pub(super) fn load_chart_info_from_dir(dir: &Path, fallback: &ChartInfo) -> ChartInfo {
    crate::mirror::flatten_single_subdir_if_needed(dir);
    if let Ok(info) = crate::mirror::load_or_synthesize_chart_info(dir, Some(&fallback.name)) {
        return info;
    }
    fallback.clone()
}

/// Backfills real device resolution (`device_width x device_height`) into an existing v3 `.rephi`
/// file in-place (preserving original `recorded_at`, payload, and filesystem `mtime`).
/// Returns `Ok(true)` if updated, `Ok(false)` if already populated and `overwrite == false`.
pub fn backfill_rephi_device_resolution(
    rephi_path: &Path,
    device_width: u32,
    device_height: u32,
    overwrite: bool,
) -> Result<bool> {
    if device_width == 0 || device_height == 0 {
        anyhow::bail!("device resolution must be non-zero");
    }
    let orig_mtime = std::fs::metadata(rephi_path)?.modified().ok();
    let Some(manifest) = read_v3_file(rephi_path, true)? else {
        anyhow::bail!("not a v3 binary .rephi file: {}", rephi_path.display());
    };
    if !overwrite && manifest.device_width > 0 && manifest.device_height > 0 {
        return Ok(false);
    }

    #[cfg(not(target_arch = "wasm32"))]
    let recorded_at_unix = DateTime::parse_from_rfc3339(&manifest.recorded_at)
        .map(|dt| dt.timestamp())
        .unwrap_or(0);
    #[cfg(target_arch = "wasm32")]
    let recorded_at_unix = manifest.recorded_at.parse::<i64>().unwrap_or(0);

    let tmp_path = rephi_path.with_extension("rephi.res.tmp");
    write_v3_file(
        &tmp_path,
        recorded_at_unix,
        manifest.duration,
        &manifest.chart_hash,
        &manifest.info,
        &manifest.config,
        &manifest.summary,
        &manifest.judgements,
        &manifest.touches,
        device_width,
        device_height,
    )?;

    // Verify before replacing
    let verified = read_v3_file(&tmp_path, true)?
        .ok_or_else(|| anyhow!("backfill verify failed for {}", rephi_path.display()))?;
    if verified.device_width != device_width || verified.device_height != device_height {
        let _ = std::fs::remove_file(&tmp_path);
        anyhow::bail!("device resolution verification mismatch");
    }
    if let Some(mt) = orig_mtime {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&tmp_path) {
            let _ = f.set_modified(mt);
        }
    }
    std::fs::rename(&tmp_path, rephi_path)?;
    Ok(true)
}

pub fn save_rephi(
    chart_dir: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
) -> Result<PathBuf> {
    save_rephi_with_device_res(chart_dir, chart_hash, info, config, raw_frames, 0, 0)
}

pub fn save_rephi_with_device_res(
    _chart_dir: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
    device_width: u32,
    device_height: u32,
) -> Result<PathBuf> {
    let replays_dir = replays_dir_path();
    std::fs::create_dir_all(&replays_dir)?;
    #[cfg(not(target_arch = "wasm32"))]
    let ts = Local::now().format("%Y%m%d_%H%M%S").to_string();
    #[cfg(target_arch = "wasm32")]
    let ts = "wasm".to_string();
    let safe_name: String = info
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    let out_path = replays_dir.join(format!("{ts}_{safe_name}.rephi"));
    save_rephi_to_path_with_device_res(
        &out_path,
        chart_hash,
        info,
        config,
        raw_frames,
        device_width,
        device_height,
    )?;
    Ok(out_path)
}

/// Saves a v3 pure-binary `.rephi` file (`RPHI` + uncompressed EXIF fast-index + Zstd-9 payload):
/// - Uncompressed EXIF header for instant list scanning without Zstd decompression
/// - Raw byte-stream chart hash, bit-packed options, all necessary chart/config metadata
/// - Pruned, delta+varint+quantized judgement & touch streams compressed with Zstd-9
pub fn save_rephi_to_path(
    out_path: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
) -> Result<()> {
    save_rephi_to_path_with_device_res(out_path, chart_hash, info, config, raw_frames, 0, 0)
}

pub fn save_rephi_to_path_with_device_res(
    out_path: &Path,
    chart_hash: &str,
    info: &ChartInfo,
    config: &Config,
    raw_frames: &[Vec<u8>],
    device_width: u32,
    device_height: u32,
) -> Result<()> {
    let (duration, summary, judgements, touches) = extract_rephi_metadata_from_frames(raw_frames);

    #[cfg(not(target_arch = "wasm32"))]
    let recorded_at_unix = Utc::now().timestamp();
    #[cfg(target_arch = "wasm32")]
    let recorded_at_unix = 0i64;

    write_v3_file(
        out_path,
        recorded_at_unix,
        duration,
        chart_hash,
        info,
        config,
        &summary,
        &judgements,
        &touches,
        device_width,
        device_height,
    )
}

pub fn inspect_rephi_manifest(path: &Path) -> Result<RephiInspectInfo> {
    if let Some(manifest) = read_v3_file(path, false)? {
        let cache_hit = find_cached_chart_for_manifest(
            &manifest.chart_hash,
            &manifest.chart_name,
            Some(&manifest.info),
        )
        .is_some();
        return Ok(RephiInspectInfo {
            path: path.to_path_buf(),
            version: manifest.version,
            chart_hash: manifest.chart_hash,
            chart_name: manifest.chart_name,
            chart_level: manifest.info.level,
            recorded_at: manifest.recorded_at,
            duration: manifest.duration,
            device_width: manifest.device_width,
            device_height: manifest.device_height,
            summary: manifest.summary,
            cache_hit,
            has_embedded_chart: false,
        });
    }

    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;
    let mut manifest: RephiManifest = {
        let f = zip.by_name("manifest.json").context("missing manifest.json in .rephi")?;
        let mut s = String::new();
        f.take(MAX_REPHI_JSON_BYTES + 1).read_to_string(&mut s)?;
        if s.len() as u64 > MAX_REPHI_JSON_BYTES {
            anyhow::bail!("manifest.json exceeds maximum allowed size");
        }
        parse_legacy_manifest_json(&s)?
    };
    let mut has_embedded_chart = false;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.name().starts_with("chart/") && !entry.name().ends_with('/') {
                has_embedded_chart = true;
                break;
            }
        }
    }
    // Backfill duration & summary from replay.bin for legacy v1 .rephi files
    if manifest.summary.total_frames == 0 {
        if let Ok(f) = zip.by_name("replay.bin") {
            let mut buf = Vec::new();
            if f.take(MAX_REPHI_BIN_BYTES + 1).read_to_end(&mut buf).is_ok()
                && (buf.len() as u64) <= MAX_REPHI_BIN_BYTES
            {
                let mut raw_frames = Vec::new();
                let mut off = 0usize;
                while off + 4 <= buf.len() {
                    let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                    off += 4;
                    let Some(end) = off.checked_add(len) else {
                        break;
                    };
                    if end > buf.len() {
                        break;
                    }
                    raw_frames.push(buf[off..end].to_vec());
                    off = end;
                }
                let (dur, stats, _, _) = extract_rephi_metadata_from_frames(&raw_frames);
                manifest.duration = dur;
                manifest.summary = stats;
            }
        }
    }
    let cache_hit = find_cached_chart_for_manifest(
        &manifest.chart_hash,
        &manifest.chart_name,
        Some(&manifest.info),
    )
    .is_some();
    Ok(RephiInspectInfo {
        path: path.to_path_buf(),
        version: manifest.version,
        chart_hash: manifest.chart_hash,
        chart_name: manifest.chart_name,
        chart_level: manifest.info.level,
        recorded_at: manifest.recorded_at,
        duration: manifest.duration,
        device_width: manifest.device_width,
        device_height: manifest.device_height,
        summary: manifest.summary,
        cache_hit,
        has_embedded_chart,
    })
}

pub(super) fn events_from_manifest(manifest: &RephiManifest) -> Vec<GameSyncEvent> {
    // Reconstruct timeline from manifest.judgements + manifest.touches, carrying active touch state across judgement frames
    let mut timeline: Vec<(f64, bool, Option<Vec<(f32, f32)>>, Vec<MirrorJudgeEvent>)> =
        Vec::with_capacity(manifest.touches.len() + manifest.judgements.len());
    for tf in &manifest.touches {
        timeline.push((
            tf.time,
            tf.paused,
            Some(tf.points.iter().map(|p| (p[0], p[1])).collect()),
            Vec::new(),
        ));
    }
    for jr in &manifest.judgements {
        let (t, ev) = match *jr {
            RephiJudgeRecord::HoldStart {
                time,
                line_id,
                note_id,
                perfect,
            } => (
                time,
                MirrorJudgeEvent::HoldStart {
                    time,
                    line_id,
                    note_id,
                    perfect,
                },
            ),
            RephiJudgeRecord::Judged {
                time,
                line_id,
                note_id,
                kind,
                diff,
            } => (
                time,
                MirrorJudgeEvent::Judged {
                    time,
                    line_id,
                    note_id,
                    kind,
                    diff,
                },
            ),
        };
        timeline.push((t, false, None, vec![ev]));
    }
    timeline.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.2.is_some().cmp(&a.2.is_some())));

    let mut cur_touches: Vec<(f32, f32)> = Vec::new();
    let mut cur_paused = false;
    let mut out: Vec<GameSyncEvent> = Vec::with_capacity(timeline.len());
    for (t, paused, touches_opt, judgements) in timeline {
        if let Some(pts) = touches_opt {
            cur_touches = pts;
            cur_paused = paused;
        }
        if let Some(GameSyncEvent::Frame {
            res_time: prev_t,
            touches: prev_pts,
            judgements: prev_j,
            paused: prev_p,
            ..
        }) = out.last_mut()
        {
            if (t - *prev_t).abs() < 1e-6 {
                *prev_pts = cur_touches.clone();
                *prev_p = cur_paused;
                prev_j.extend(judgements);
                continue;
            }
        }
        out.push(GameSyncEvent::Frame {
            state_phase: 2,
            tm_now: t,
            res_time: t,
            paused: cur_paused,
            touches: cur_touches.clone(),
            judgements,
        });
    }
    out
}

pub(super) const MAX_REPHI_JSON_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const MAX_REPHI_BIN_BYTES: u64 = 128 * 1024 * 1024;
pub(super) const MAX_CHART_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_CHART_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn sanitize_chart_hash_dir_name(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(128)
        .collect();
    if clean.is_empty() {
        "unknown_chart".to_string()
    } else {
        clean
    }
}

pub(super) fn copy_capped<R: Read, W: Write>(reader: R, writer: &mut W, max_bytes: u64) -> Result<u64> {
    let mut limited = reader.take(max_bytes + 1);
    let written = std::io::copy(&mut limited, writer)?;
    if written > max_bytes {
        anyhow::bail!("archive entry exceeds size limit ({max_bytes} bytes)");
    }
    Ok(written)
}

pub(super) fn extract_chart_zip_to(zip_path: &Path, dst_dir: &Path) -> Result<()> {
    let file = File::open(zip_path).with_context(|| format!("cannot open chart {}", zip_path.display()))?;
    let mut zip = ZipArchive::new(file)?;
    if zip.len() > 4096 {
        anyhow::bail!("chart archive contains too many entries ({})", zip.len());
    }
    let _ = std::fs::remove_dir_all(dst_dir);
    std::fs::create_dir_all(dst_dir)?;
    let mut total_written = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        if entry.is_dir() {
            std::fs::create_dir_all(dst_dir.join(&enclosed))?;
            continue;
        }
        let out = dst_dir.join(&enclosed);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut dst = File::create(&out)?;
        total_written = total_written.saturating_add(copy_capped(entry, &mut dst, MAX_CHART_ENTRY_BYTES)?);
        if total_written > MAX_CHART_TOTAL_BYTES {
            anyhow::bail!("chart archive total uncompressed size exceeds limit");
        }
    }
    Ok(())
}

pub(crate) fn load_rephi(
    path: &Path,
    chart_override: Option<&Path>,
) -> Result<(RephiManifest, Vec<GameSyncEvent>, PathBuf)> {
    if let Some(mut manifest) = read_v3_file(path, true)? {
        let safe_hash = sanitize_chart_hash_dir_name(&manifest.chart_hash);
        let events = events_from_manifest(&manifest);

        let work_dir = if let Some(ov) = chart_override {
            if ov.is_dir() {
                ov.to_path_buf()
            } else if ov.is_file() {
                let work_dir = crate::embedded_assets::desktop_app_dir("server")
                    .join("cache")
                    .join("rephi_work")
                    .join(&safe_hash);
                extract_chart_zip_to(ov, &work_dir)?;
                work_dir
            } else {
                anyhow::bail!("chart override path does not exist: {}", ov.display());
            }
        } else if let Some(cached_dir) = find_cached_chart_for_manifest(
            &safe_hash,
            &manifest.chart_name,
            Some(&manifest.info),
        ) {
            cached_dir
        } else {
            anyhow::bail!("未找到谱面: {}", manifest.chart_name);
        };

        manifest.info = load_chart_info_from_dir(&work_dir, &manifest.info);
        return Ok((manifest, events, work_dir));
    }

    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;

    let manifest: RephiManifest = {
        let f = zip.by_name("manifest.json").context("missing manifest.json in .rephi")?;
        let mut s = String::new();
        f.take(MAX_REPHI_JSON_BYTES + 1).read_to_string(&mut s)?;
        if s.len() as u64 > MAX_REPHI_JSON_BYTES {
            anyhow::bail!("manifest.json exceeds maximum allowed size");
        }
        parse_legacy_manifest_json(&s)?
    };
    let safe_hash = sanitize_chart_hash_dir_name(&manifest.chart_hash);

    let mut events = Vec::new();
    if let Ok(f) = zip.by_name("replay.bin") {
        let mut buf = Vec::new();
        f.take(MAX_REPHI_BIN_BYTES + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_REPHI_BIN_BYTES {
            anyhow::bail!("replay.bin exceeds maximum allowed size");
        }
        let mut off = 0usize;
        while off + 4 <= buf.len() {
            let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
            off += 4;
            let Some(end) = off.checked_add(len) else {
                break;
            };
            if end > buf.len() {
                break;
            }
            if let Some(ev) = decode_fast_frame(&buf[off..end]) {
                events.push(ev);
            }
            off = end;
        }
    }
    if events.is_empty() && (!manifest.judgements.is_empty() || !manifest.touches.is_empty()) {
        events = events_from_manifest(&manifest);
    }

    // 1. Explicit user chart override (.pez / .zip or directory)
    if let Some(ov) = chart_override {
        if ov.is_dir() {
            return Ok((manifest, events, ov.to_path_buf()));
        }
        if ov.is_file() {
            let work_dir = crate::embedded_assets::desktop_app_dir("server")
                .join("cache")
                .join("rephi_work")
                .join(&safe_hash);
            extract_chart_zip_to(ov, &work_dir)?;
            return Ok((manifest, events, work_dir));
        }
    }

    // 2. Resolve by chart_hash (primary) or metadata-scored cache match (id/name/level/charter)
    if let Some(cached_dir) = find_cached_chart_for_manifest(
        &safe_hash,
        &manifest.chart_name,
        Some(&manifest.info),
    ) {
        return Ok((manifest, events, cached_dir));
    }

    // 3. Legacy v1 fallback: extract embedded chart/ entries if present (Zip-Slip & size guarded)
    let mut has_embedded = false;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.enclosed_name().is_some_and(|p| p.starts_with("chart")) && !entry.is_dir() {
                has_embedded = true;
                break;
            }
        }
    }
    if has_embedded {
        if zip.len() > 4096 {
            anyhow::bail!(".rephi archive contains too many entries ({})", zip.len());
        }
        let work_dir = crate::embedded_assets::desktop_app_dir("server")
            .join("cache")
            .join("rephi_work")
            .join(&safe_hash);
        let _ = std::fs::remove_dir_all(&work_dir);
        std::fs::create_dir_all(&work_dir)?;
        let mut total_written = 0u64;
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let Ok(rel) = enclosed.strip_prefix("chart") else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let out = work_dir.join(rel);
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut dst = File::create(&out)?;
            total_written = total_written.saturating_add(copy_capped(entry, &mut dst, MAX_CHART_ENTRY_BYTES)?);
            if total_written > MAX_CHART_TOTAL_BYTES {
                anyhow::bail!(".rephi embedded chart size exceeds limit");
            }
        }
        return Ok((manifest, events, work_dir));
    }

    Err(anyhow!("未找到谱面: {}", manifest.chart_name))
}
