//! 16-byte binary WebSocket framing and all 10 LIVE_OPEN_PLATFORM_* event schemas.

#[allow(unused_imports)]
use super::*;

// ==================== BILIBILI 16-BYTE BINARY PACKET FRAMING ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiliPacket {
    pub protover: u16,
    pub op: u32,
    pub seq: u32,
    pub body: Vec<u8>,
}

/// Encodes a Bilibili WebSocket binary packet with a 16-byte big-endian header.
pub fn encode_bili_packet(op: u32, protover: u16, seq: u32, body: &[u8]) -> Vec<u8> {
    let total_len = (HEADER_LEN as usize + body.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(&HEADER_LEN.to_be_bytes());
    out.extend_from_slice(&protover.to_be_bytes());
    out.extend_from_slice(&op.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Decodes one or more concatenated Bilibili binary packets, recursively decompressing
/// `protover == 2` (zlib) payloads into inner packets.
pub fn decode_bili_packets(buf: &[u8]) -> Result<Vec<BiliPacket>> {
    let mut out = Vec::new();
    decode_bili_packets_inner(buf, 0, &mut out)?;
    Ok(out)
}

pub(super) fn decode_bili_packets_inner(buf: &[u8], depth: u8, out: &mut Vec<BiliPacket>) -> Result<()> {
    if depth > 4 {
        bail!("Bilibili packet nesting depth exceeded");
    }
    let mut offset = 0usize;
    while offset + 16 <= buf.len() {
        let packet_len = u32::from_be_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ]) as usize;
        let header_len = u16::from_be_bytes([buf[offset + 4], buf[offset + 5]]) as usize;
        let protover = u16::from_be_bytes([buf[offset + 6], buf[offset + 7]]);
        let op = u32::from_be_bytes([
            buf[offset + 8],
            buf[offset + 9],
            buf[offset + 10],
            buf[offset + 11],
        ]);
        let seq = u32::from_be_bytes([
            buf[offset + 12],
            buf[offset + 13],
            buf[offset + 14],
            buf[offset + 15],
        ]);

        if packet_len < header_len || header_len < 16 || offset + packet_len > buf.len() {
            bail!(
                "malformed Bilibili packet: packet_len={packet_len}, header_len={header_len}, remaining={}",
                buf.len() - offset
            );
        }
        let body = &buf[offset + header_len..offset + packet_len];
        if op == OP_SEND_SMS_REPLY && protover == PROTO_ZLIB {
            const MAX_ZLIB_DECOMPRESSED_BYTES: usize = 4 * 1024 * 1024;
            let decompressed = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
                body,
                MAX_ZLIB_DECOMPRESSED_BYTES,
            )
            .map_err(|e| anyhow!("zlib decompress failed: {e:?}"))?;
            decode_bili_packets_inner(&decompressed, depth + 1, out)?;
        } else {
            out.push(BiliPacket {
                protover,
                op,
                seq,
                body: body.to_vec(),
            });
        }
        offset += packet_len;
    }
    Ok(())
}

// ==================== ALL 10 OFFICIAL `LIVE_OPEN_PLATFORM_*` EVENT SCHEMAS ====================

#[derive(Clone, Debug, Default, Deserialize)]
pub struct DmData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub msg: String,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub dm_type: i32,
    #[serde(default)]
    pub emoji_img_url: String,
    #[serde(default)]
    pub reply_open_id: String,
    #[serde(default)]
    pub reply_uname: String,
    #[serde(default)]
    pub is_admin: i32,
    #[serde(default)]
    pub glory_level: i32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ComboInfo {
    #[serde(default)]
    pub combo_base_num: u32,
    #[serde(default)]
    pub combo_count: u32,
    #[serde(default)]
    pub combo_id: String,
    #[serde(default)]
    pub combo_timeout: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BlindGiftInfo {
    #[serde(default)]
    pub blind_gift_id: i64,
    #[serde(default)]
    pub status: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SendGiftData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub gift_id: i64,
    #[serde(default)]
    pub gift_name: String,
    #[serde(default)]
    pub gift_num: u32,
    /// Unit price in 1/1000 RMB (1000 == ¥1.00)
    #[serde(default)]
    pub price: i64,
    #[serde(default)]
    pub r_price: i64,
    #[serde(default)]
    pub paid: bool,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub gift_icon: String,
    #[serde(default)]
    pub combo_gift: bool,
    #[serde(default)]
    pub combo_info: Option<ComboInfo>,
    #[serde(default)]
    pub blind_gift: Option<BlindGiftInfo>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SuperChatData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub message_id: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub rmb: f32,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub start_time: i64,
    #[serde(default)]
    pub end_time: i64,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SuperChatDelData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub message_ids: Vec<i64>,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GuardUserInfo {
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uface: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GuardData {
    #[serde(default)]
    pub user_info: GuardUserInfo,
    #[serde(default)]
    pub guard_level: u8,
    #[serde(default)]
    pub guard_num: u32,
    #[serde(default)]
    pub guard_unit: String,
    /// Price in 1/1000 RMB
    #[serde(default)]
    pub price: i64,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub msg_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LikeData {
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub like_text: String,
    #[serde(default)]
    pub like_count: u32,
    #[serde(default)]
    pub fans_medal_wearing_status: bool,
    #[serde(default)]
    pub fans_medal_name: String,
    #[serde(default)]
    pub fans_medal_level: u8,
    #[serde(default)]
    pub msg_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct RoomEnterData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uface: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LiveStatusData {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub open_id: String,
    #[serde(default)]
    pub union_id: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(default)]
    pub area_name: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct InteractionEndData {
    #[serde(default)]
    pub game_id: String,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug)]
pub enum BiliOpenMessage {
    Dm(DmData),
    SendGift(SendGiftData),
    SuperChat(SuperChatData),
    SuperChatDel(SuperChatDelData),
    Guard(GuardData),
    Like(LikeData),
    RoomEnter(RoomEnterData),
    LiveStart(LiveStatusData),
    LiveEnd(LiveStatusData),
    InteractionEnd(InteractionEndData),
    Unknown { cmd: String },
}

/// Parses an incoming `OP_SEND_SMS_REPLY` JSON payload into a typed `BiliOpenMessage`.
pub fn parse_open_platform_json(raw: &str) -> Result<BiliOpenMessage> {
    let val: serde_json::Value = serde_json::from_str(raw)?;
    let cmd = val
        .get("cmd")
        .and_then(|c| c.as_str())
        .unwrap_or_default()
        .to_string();
    let data = val.get("data").cloned().unwrap_or(serde_json::Value::Null);
    let msg = match cmd.as_str() {
        CMD_DM => BiliOpenMessage::Dm(serde_json::from_value(data)?),
        CMD_SEND_GIFT => BiliOpenMessage::SendGift(serde_json::from_value(data)?),
        CMD_SUPER_CHAT => BiliOpenMessage::SuperChat(serde_json::from_value(data)?),
        CMD_SUPER_CHAT_DEL => BiliOpenMessage::SuperChatDel(serde_json::from_value(data)?),
        CMD_GUARD => BiliOpenMessage::Guard(serde_json::from_value(data)?),
        CMD_LIKE => BiliOpenMessage::Like(serde_json::from_value(data)?),
        CMD_LIVE_ROOM_ENTER => BiliOpenMessage::RoomEnter(serde_json::from_value(data)?),
        CMD_LIVE_START => BiliOpenMessage::LiveStart(serde_json::from_value(data)?),
        CMD_LIVE_END => BiliOpenMessage::LiveEnd(serde_json::from_value(data)?),
        CMD_INTERACTION_END => BiliOpenMessage::InteractionEnd(serde_json::from_value(data)?),
        _ => BiliOpenMessage::Unknown { cmd },
    };
    Ok(msg)
}

/// Converts a `BiliOpenMessage` into PLM's `LiveEvent` (if applicable).
pub fn to_plm_live_event(msg: BiliOpenMessage) -> Option<crate::meta_window::LiveEvent> {
    use crate::meta_window::LiveEvent;
    match msg {
        BiliOpenMessage::Dm(d) => {
            let medal_name = if d.fans_medal_wearing_status && !d.fans_medal_name.trim().is_empty()
            {
                Some(d.fans_medal_name)
            } else {
                None
            };
            let base_text = if d.msg.trim().is_empty() && d.dm_type == 1 {
                "[表情]".to_string()
            } else {
                d.msg
            };
            let text = if !d.reply_uname.trim().is_empty()
                && !base_text.trim_start().starts_with('@')
            {
                format!("@{} {}", d.reply_uname.trim(), base_text)
            } else {
                base_text
            };
            Some(LiveEvent::Danmaku {
                user: d.uname,
                text,
                guard_level: d.guard_level,
                medal_name,
                medal_level: d.fans_medal_level,
            })
        }
        BiliOpenMessage::SendGift(g) => {
            let count = g.gift_num.max(1);
            let price = if g.paid && g.price > 0 {
                let total_rmb = (g.price as f32 * count as f32) / 1000.0;
                if total_rmb >= 0.01 {
                    Some(total_rmb)
                } else {
                    None
                }
            } else {
                None
            };
            Some(LiveEvent::Gift {
                user: g.uname,
                gift_name: g.gift_name,
                count,
                price,
            })
        }
        BiliOpenMessage::SuperChat(sc) => {
            let medal_name =
                if sc.fans_medal_wearing_status && !sc.fans_medal_name.trim().is_empty() {
                    Some(sc.fans_medal_name)
                } else {
                    None
                };
            Some(LiveEvent::SuperChat {
                user: sc.uname,
                text: sc.message,
                price: sc.rmb.max(1.0),
                guard_level: sc.guard_level,
                medal_name,
                medal_level: sc.fans_medal_level,
                message_id: (sc.message_id != 0).then_some(sc.message_id),
            })
        }
        BiliOpenMessage::SuperChatDel(del) => Some(LiveEvent::SuperChatDel {
            message_ids: del.message_ids,
        }),
        BiliOpenMessage::Guard(g) => Some(LiveEvent::Guard {
            user: g.user_info.uname,
            level: if g.guard_level == 0 { 3 } else { g.guard_level },
            count: g.guard_num.max(1),
            unit: (!g.guard_unit.trim().is_empty()).then_some(g.guard_unit),
        }),
        BiliOpenMessage::Like(l) => Some(LiveEvent::Like {
            user: l.uname,
            count: l.like_count.max(1),
        }),
        BiliOpenMessage::RoomEnter(e) => Some(LiveEvent::Enter {
            user: e.uname,
            guard_level: 0,
        }),
        BiliOpenMessage::LiveStart(s) => Some(LiveEvent::LiveStart {
            room_id: s.room_id,
            title: s.title,
            area_name: s.area_name,
        }),
        BiliOpenMessage::LiveEnd(s) => Some(LiveEvent::LiveEnd {
            room_id: s.room_id,
            title: s.title,
            area_name: s.area_name,
        }),
        BiliOpenMessage::InteractionEnd(e) => Some(LiveEvent::InteractionEnd {
            game_id: e.game_id,
        }),
        BiliOpenMessage::Unknown { .. } => None,
    }
}

/// Parses a raw `OP_SEND_SMS_REPLY` JSON payload and ingests it directly into PLM.
/// Returns `Ok(true)` if the message was recognized and ingested (and sets `interaction_ended = true`
/// when `LIVE_OPEN_PLATFORM_INTERACTION_END` is received).
pub fn ingest_open_platform_json(raw: &str, interaction_ended: &mut bool) -> Result<bool> {
    let msg = parse_open_platform_json(raw)?;
    if matches!(msg, BiliOpenMessage::InteractionEnd(_)) {
        *interaction_ended = true;
    }
    if let Some(ev) = to_plm_live_event(msg) {
        let _ = crate::meta_window::ingest_live_event(ev);
        Ok(true)
    } else {
        Ok(false)
    }
}

