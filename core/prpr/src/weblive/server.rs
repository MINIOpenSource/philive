//! Embedded HTTP/SSE server and static asset routing for WebLive.

#[allow(unused_imports)]
use super::*;

#[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
pub fn start_server() {}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub fn start_server() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("philive-weblive".to_string())
        .spawn(|| {
            let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                let Ok(listener) = tokio::net::TcpListener::bind(("0.0.0.0", WEBLIVE_PORT)).await else {
                    return;
                };
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    tokio::spawn(handle_client(stream));
                }
            });
        });
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) static WEBLIVE_WASM: &[u8] = include_bytes!("../../../../weblive-wasm/dist/weblive_wasm.wasm");

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) static PRPR_WEBLIVE_WASM: &[u8] = include_bytes!("../../../../weblive-wasm/dist/prpr-weblive.wasm");

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) static GL_JS: &str = include_str!("../../../../vendor/prpr-miniquad/js/gl.js");

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(hi), Some(lo)) = (h(bytes[i + 1]), h(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) fn safe_join(root: &std::path::Path, rel: &str) -> Option<PathBuf> {
    let decoded = percent_decode(rel);
    let mut p = root.to_path_buf();
    for comp in std::path::Path::new(&decoded).components() {
        match comp {
            std::path::Component::Normal(seg) => p.push(seg),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(p)
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) fn resolve_assets_root() -> Option<PathBuf> {
    let cwd_assets = PathBuf::from("assets");
    if cwd_assets.is_dir() {
        return Some(cwd_assets);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let a = dir.join("assets");
            if a.is_dir() {
                return Some(a);
            }
            if let Some(p1) = dir.parent().and_then(|p| p.parent()) {
                let b = p1.join("assets");
                if b.is_dir() {
                    return Some(b);
                }
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) fn guess_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".yml") || lower.ends_with(".yaml") || lower.ends_with(".txt") || lower.ends_with(".pec") {
        "text/plain; charset=utf-8"
    } else if lower.ends_with(".ttf") || lower.ends_with(".otf") {
        "font/ttf"
    } else if lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else {
        "application/octet-stream"
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub(super) async fn handle_client(mut stream: tokio::net::TcpStream) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let Ok(n) = stream.read(&mut chunk).await else {
            return;
        };
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if raw.len() > 32 * 1024 {
            return;
        }
    };

    let req_head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut first_line_parts = req_head.lines().next().unwrap_or("").split_whitespace();
    let method = first_line_parts.next().unwrap_or("GET");
    let full_path = first_line_parts.next().unwrap_or("/");
    let content_len: usize = req_head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0)
        .min(1024 * 1024);

    while raw.len() < header_end + content_len {
        let Ok(n) = stream.read(&mut chunk).await else {
            break;
        };
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let body_bytes = &raw[header_end..raw.len().min(header_end + content_len)];

    let mut parts = full_path.splitn(2, '?');
    let raw_clean_path = parts.next().unwrap_or("/");
    let clean_path = raw_clean_path.strip_prefix("/assets").unwrap_or(raw_clean_path);
    let query = parts.next().unwrap_or("");

    if method == "OPTIONS" && clean_path.starts_with("/api/live/") {
        let _ = stream
            .write_all(
                b"HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
        let _ = stream.flush().await;
        return;
    }

    let auth_header = req_head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("authorization") {
            Some(v.trim())
        } else {
            None
        }
    });
    let http_auth_role = if clean_path.starts_with("/api/live/") {
        Some(crate::auth::AuthRole::LiveEventApi)
    } else if clean_path.starts_with("/api/") || clean_path == "/events" {
        Some(crate::auth::AuthRole::WebLive)
    } else {
        None
    };
    if let Some(role) = http_auth_role {
        if let Err(err) = crate::auth::verify_http_request(role, auth_header, query) {
            let body = format!("{{\"ok\":false,\"error\":\"{}\"}}", err);
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.flush().await;
            return;
        }
    }

    match (method, clean_path) {
        ("POST", "/api/live/event") => {
            let parsed: Result<Vec<crate::meta_window::LiveEvent>, _> =
                if let Ok(single) = serde_json::from_slice::<crate::meta_window::LiveEvent>(body_bytes) {
                    Ok(vec![single])
                } else {
                    serde_json::from_slice::<Vec<crate::meta_window::LiveEvent>>(body_bytes)
                };
            match parsed {
                Ok(events) => {
                    let accepted = events.len();
                    let mut queued = 0usize;
                    for ev in events {
                        if crate::meta_window::ingest_live_event(ev) {
                            queued += 1;
                        }
                    }
                    let resp = serde_json::json!({
                        "ok": true,
                        "accepted": accepted,
                        "queued": queued,
                    })
                    .to_string();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                        resp.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                Err(err) => {
                    let resp = serde_json::json!({ "ok": false, "error": err.to_string() }).to_string();
                    let hdr = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            }
            let _ = stream.flush().await;
            return;
        }
        ("GET", "/api/live/queue") => {
            let items: Vec<serde_json::Value> = crate::meta_window::list_queue_items()
                .into_iter()
                .map(|(tag, title)| serde_json::json!({ "tag": tag, "title": title }))
                .collect();
            let resp = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string());
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                resp.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.flush().await;
            return;
        }
        _ => {}
    }

    match clean_path {
        "/" | "/index.html" => {
            let body = INDEX_HTML.as_bytes();
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(body).await;
            let _ = stream.flush().await;
        }
        "/gl.js" => {
            let body = GL_JS.as_bytes();
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: public, max-age=3600\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(body).await;
            let _ = stream.flush().await;
        }
        "/weblive.wasm" => {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/wasm\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                WEBLIVE_WASM.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(WEBLIVE_WASM).await;
            let _ = stream.flush().await;
        }
        "/prpr-weblive.wasm" => {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/wasm\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                PRPR_WEBLIVE_WASM.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(PRPR_WEBLIVE_WASM).await;
            let _ = stream.flush().await;
        }
        "/api/chart_meta" => {
            let meta = if let Ok(g) = state().lock() {
                g.active_chart
                    .as_ref()
                    .map(|(dir, info, cfg)| (g.chart_seq, dir.clone(), info.clone(), cfg.clone()))
            } else {
                None
            };
            if let Some((seq, dir, info, config)) = meta {
                let length = build_snapshot().length;
                let mut files = Vec::new();
                for entry in walkdir::WalkDir::new(&dir).into_iter().flatten() {
                    if entry.file_type().is_file() {
                        if let Ok(rel) = entry.path().strip_prefix(&dir) {
                            files.push(rel.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
                let payload = serde_json::json!({
                    "seq": seq,
                    "length": if length > 1.0 { length } else { 600.0 },
                    "files": files,
                    "info": info,
                    "config": config,
                });
                let body = serde_json::to_vec(&payload).unwrap_or_default();
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            } else {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
            let _ = stream.flush().await;
        }
        "/api/events" => {
            let since: u64 = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("since="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let (seq, active, chart_seq, events) = if let Ok(g) = state().lock() {
                let active = g.active_chart.is_some();
                let evs: Vec<crate::mirror::GameSyncEvent> = if since == 0 {
                    Vec::new()
                } else {
                    g.sync_events
                        .iter()
                        .filter(|(s, _)| *s > since)
                        .map(|(_, ev)| ev.clone())
                        .collect()
                };
                (g.ev_seq, active, g.chart_seq, evs)
            } else {
                (since, false, 0, Vec::new())
            };
            let payload = serde_json::json!({
                "seq": seq,
                "active": active,
                "chart_seq": chart_seq,
                "events": events,
            });
            let body = serde_json::to_vec(&payload).unwrap_or_default();
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(hdr.as_bytes()).await;
            let _ = stream.write_all(&body).await;
            let _ = stream.flush().await;
        }
        "/api/cover" => {
            if let Some((bytes, mime)) = load_cover_bytes() {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(&bytes).await;
            } else {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
            let _ = stream.flush().await;
        }
        "/events" => {
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    CLIENT_COUNT.fetch_sub(1, Ordering::SeqCst);
                }
            }
            CLIENT_COUNT.fetch_add(1, Ordering::SeqCst);
            let _guard = Guard;

            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n";
            if stream.write_all(hdr.as_bytes()).await.is_err() {
                return;
            }
            let _ = stream.flush().await;

            let mut last_ev_seq: u64 = state().lock().map(|g| g.ev_seq).unwrap_or(0);
            loop {
                let mut snap = build_snapshot();
                let active = snap.active;
                if let Ok(g) = state().lock() {
                    snap.chart_seq = g.chart_seq;
                    snap.sync_events = g
                        .sync_events
                        .iter()
                        .filter(|(s, _)| *s > last_ev_seq)
                        .map(|(_, ev)| ev.clone())
                        .collect();
                    last_ev_seq = g.ev_seq;
                }
                if let Ok(json) = serde_json::to_string(&snap) {
                    let msg = format!("data: {json}\n\n");
                    if stream.write_all(msg.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = stream.flush().await;
                }
                let delay_ms = if active { 16 } else { 200 };
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
        }
        _ => {
            // Serve active chart files: /api/chart/<seq>/<rel_path>
            if let Some(rest) = clean_path.strip_prefix("/api/chart/") {
                if let Some((_seq_str, rel)) = rest.split_once('/') {
                    let chart_dir = state().lock().ok().and_then(|g| g.active_chart.as_ref().map(|(d, _, _)| d.clone()));
                    if let Some(dir) = chart_dir {
                        if let Some(file_path) = safe_join(&dir, rel) {
                            if let Ok(bytes) = tokio::fs::read(&file_path).await {
                                let mime = guess_mime(rel);
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                                    bytes.len()
                                );
                                let _ = stream.write_all(hdr.as_bytes()).await;
                                let _ = stream.write_all(&bytes).await;
                                let _ = stream.flush().await;
                                return;
                            }
                        }
                    }
                }
            }
            // Serve static PhiLive assets (fonts, respack, icons, etc.) from embedded pack or assets/
            let raw_rel = clean_path
                .strip_prefix("/assets/")
                .or_else(|| clean_path.strip_prefix('/'))
                .unwrap_or("");
            let rel = match raw_rel {
                "font.ttf" => "google_sans_flex_regular.ttf",
                "bold.ttf" => "google_sans_flex_bold.ttf",
                "phigros.ttf" => "google_sans_flex_display.ttf",
                other => other,
            };
            if !rel.is_empty() {
                let decoded = percent_decode(rel);
                #[cfg(target_env = "ohos")]
                let ohos_bytes = if decoded.contains("..") {
                    None
                } else {
                    std::fs::read(format!(
                        "/data/storage/el1/bundle/entry/resources/resfile/assets/{decoded}"
                    ))
                    .ok()
                };
                #[cfg(not(target_env = "ohos"))]
                let ohos_bytes: Option<Vec<u8>> = None;

                let disk_bytes = ohos_bytes.or_else(|| {
                    resolve_assets_root()
                        .and_then(|root| safe_join(&root, rel))
                        .and_then(|p| std::fs::read(p).ok())
                });
                let bytes_opt = disk_bytes.or_else(|| {
                    if decoded.contains("..") {
                        None
                    } else {
                        crate::embedded_assets::read_asset(&decoded)
                    }
                });
                if let Some(bytes) = bytes_opt {
                    let mime = guess_mime(rel);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: public, max-age=86400\r\nConnection: close\r\n\r\n",
                        bytes.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&bytes).await;
                    let _ = stream.flush().await;
                    return;
                }
            }
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            let _ = stream.flush().await;
        }
    }
}

