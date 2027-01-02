//! Minimal async RFC 6455 WebSocket client over rustls.

#[allow(unused_imports)]
use super::*;

// ==================== MINIMAL ASYNC RFC 6455 WEBSOCKET OVER RUSTLS ====================

pub(super) trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

pub(super) struct WsConn {
    pub(super) stream: Box<dyn AsyncStream>,
    pub(super) read_buf: Vec<u8>,
}

impl WsConn {
    pub(super) async fn connect(ws_url: &str) -> Result<Self> {
        let parsed = url::Url::parse(ws_url).with_context(|| format!("invalid ws url: {ws_url}"))?;
        let is_tls = match parsed.scheme() {
            "wss" => true,
            "ws" => false,
            other => bail!("unsupported websocket scheme: {other}"),
        };
        let host = parsed
            .host_str()
            .ok_or_else(|| anyhow!("missing host in ws url"))?
            .to_string();
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| anyhow!("missing port in ws url"))?;
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => {
                if parsed.path().is_empty() {
                    "/".to_string()
                } else {
                    parsed.path().to_string()
                }
            }
        };

        let tcp = TcpStream::connect((host.as_str(), port))
            .await
            .with_context(|| format!("TCP connect to {host}:{port} failed"))?;
        let _ = tcp.set_nodelay(true);

        let mut stream: Box<dyn AsyncStream> = if is_tls {
            ensure_rustls_provider();
            let mut root_store = rustls::RootCertStore::empty();
            root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let tls_cfg = rustls::ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth();
            let connector = tokio_rustls::TlsConnector::from(Arc::new(tls_cfg));
            let server_name = rustls_pki_types::ServerName::try_from(host.clone())
                .map_err(|_| anyhow!("invalid TLS server name: {host}"))?;
            let tls = connector
                .connect(server_name, tcp)
                .await
                .with_context(|| format!("TLS handshake to {host}:{port} failed"))?;
            Box::new(tls)
        } else {
            Box::new(tcp)
        };

        // RFC 6455 HTTP/1.1 Upgrade handshake
        let key_bytes: [u8; 16] = rand::random();
        let ws_key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
        let host_hdr = if (is_tls && port == 443) || (!is_tls && port == 80) {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let req = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
Host: {host_hdr}\r\n\
Upgrade: websocket\r\n\
Connection: Upgrade\r\n\
Sec-WebSocket-Key: {ws_key}\r\n\
Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await?;

        let mut read_buf = Vec::with_capacity(4096);
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            if let Some(pos) = read_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if read_buf.len() > 16384 {
                bail!("WebSocket handshake response too large");
            }
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                bail!("EOF during WebSocket handshake");
            }
            read_buf.extend_from_slice(&tmp[..n]);
        };

        let resp_hdr = String::from_utf8_lossy(&read_buf[..header_end]).to_string();
        let first_line = resp_hdr.lines().next().unwrap_or_default();
        if !first_line.contains("101") {
            bail!("WebSocket upgrade rejected: {first_line}");
        }

        // Verify Sec-WebSocket-Accept
        let mut sha = Sha1::new();
        sha.update(ws_key.as_bytes());
        sha.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let expected_accept = base64::engine::general_purpose::STANDARD.encode(sha.finalize());
        let accept_ok = resp_hdr.lines().any(|line| {
            line.split_once(':')
                .map(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("sec-websocket-accept")
                        && v.trim() == expected_accept
                })
                .unwrap_or(false)
        });
        if !accept_ok {
            bail!("WebSocket Sec-WebSocket-Accept mismatch");
        }

        let leftover = read_buf.split_off(header_end);
        Ok(Self {
            stream,
            read_buf: leftover,
        })
    }

    pub(super) async fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | (opcode & 0x0F)); // FIN=1
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8)); // MASK=1
        } else if len <= u16::MAX as usize {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        let mask: [u8; 4] = rand::random();
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame).await?;
        self.stream.flush().await?;
        Ok(())
    }

    pub(super) async fn send_binary(&mut self, payload: &[u8]) -> Result<()> {
        self.write_frame(0x2, payload).await
    }

    pub(super) async fn send_pong(&mut self, payload: &[u8]) -> Result<()> {
        self.write_frame(0xA, payload).await
    }

    pub(super) async fn send_close(&mut self) {
        let _ = self.write_frame(0x8, &[]).await;
    }

    pub(super) async fn read_exact_buffered(&mut self, dst: &mut [u8]) -> Result<()> {
        let mut filled = 0usize;
        if !self.read_buf.is_empty() {
            let take = dst.len().min(self.read_buf.len());
            dst[..take].copy_from_slice(&self.read_buf[..take]);
            self.read_buf.drain(..take);
            filled += take;
        }
        if filled < dst.len() {
            self.stream.read_exact(&mut dst[filled..]).await?;
        }
        Ok(())
    }

    /// Reads the next complete data frame (Binary or Text), automatically replying to Ping frames.
    /// Returns `Ok(None)` on Close frame.
    pub(super) async fn read_message(&mut self) -> Result<Option<Vec<u8>>> {
        let mut assembled = Vec::new();
        loop {
            let mut hdr = [0u8; 2];
            self.read_exact_buffered(&mut hdr).await?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0F;
            let masked = (hdr[1] & 0x80) != 0;
            let mut len = (hdr[1] & 0x7F) as u64;
            if len == 126 {
                let mut ext = [0u8; 2];
                self.read_exact_buffered(&mut ext).await?;
                len = u16::from_be_bytes(ext) as u64;
            } else if len == 127 {
                let mut ext = [0u8; 8];
                self.read_exact_buffered(&mut ext).await?;
                len = u64::from_be_bytes(ext);
            }
            if len > 16 * 1024 * 1024 {
                bail!("WebSocket frame too large: {len}");
            }
            let mask_key = if masked {
                let mut mk = [0u8; 4];
                self.read_exact_buffered(&mut mk).await?;
                Some(mk)
            } else {
                None
            };
            let mut payload = vec![0u8; len as usize];
            if !payload.is_empty() {
                self.read_exact_buffered(&mut payload).await?;
                if let Some(mk) = mask_key {
                    for (i, b) in payload.iter_mut().enumerate() {
                        *b ^= mk[i & 3];
                    }
                }
            }

            match opcode {
                0x8 => {
                    // Close
                    let _ = self.write_frame(0x8, &[]).await;
                    return Ok(None);
                }
                0x9 => {
                    // Ping -> Pong
                    let _ = self.send_pong(&payload).await;
                    continue;
                }
                0xA => {
                    // Pong -> ignore
                    continue;
                }
                0x0 | 0x1 | 0x2 => {
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return Ok(Some(assembled));
                    }
                }
                _ => {}
            }
        }
    }
}

