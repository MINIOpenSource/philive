// PhiLive Bilibili Live Open Platform signing relay daemon (100% Go stdlib, zero external deps).
//
// Keeps BILI_ACCESS_KEY_ID, BILI_ACCESS_KEY_SECRET, and BILI_APP_ID strictly on the server.
// Public endpoints (RELAY_BIND, default 127.0.0.1:29490):
//   - GET  /health     -> {"ok":true,"active_sessions":N} (also refreshes /philivenow cache)
//   - GET  /philivenow -> plain integer from lock-free atomic cache (zero lock, high concurrency)
//   - POST /s          -> body = raw anchor code, header X-Pow: <unix_ts>:<nonce> (18-bit SHA-256 PoW)
//   - POST /h          -> body = raw game_id (refreshes local keepalive; server batches /v2/app/batchHeartbeat every 20s)
//   - POST /e          -> body = raw game_id (ends registered session via /v2/app/end)
// Loopback status endpoint (ADMIN_BIND, default 127.0.0.1:29491):
//   - GET  /           -> space-aligned plain-text table of active rooms (curl localhost:29491)
package main

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/md5"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"log/slog"
	"math/bits"
	"net"
	"net/http"
	"os"
	"os/signal"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
	"unicode"
)

const (
	defaultAPIBase     = "https://live-open.biliapi.com"
	maxBodyBytes       = 256
	defaultPowBits     = 18
	defaultMaxSessions = 200
	maxRateBuckets     = 16384
	clientStaleTimeout = 65 * time.Second
	batchHBInterval    = 20 * time.Second
	deadTTL            = 2 * time.Minute
)

// Optional compile-time defaults injected via -ldflags "-X main.default...=...".
// Environment variables always take precedence when set.
var (
	defaultAppID           = "1800340330838"
	defaultAccessKeyID     = ""
	defaultAccessKeySecret = ""
)

type sessionEntry struct {
	roomID    int64
	uid       int64
	uname     string
	startedAt time.Time
	lastSeen  time.Time
}

type relayServer struct {
	accessKeyID     string
	accessKeySecret string
	appID           int64
	apiBase         string
	relayToken      string
	powBits         int
	maxSessions     int
	trustedProxies  []*net.IPNet
	client          *http.Client
	logger          *slog.Logger

	cachedActive atomic.Int64

	rateMu sync.Mutex
	hits   map[string][]time.Time

	powMu   sync.Mutex
	usedPow map[string]time.Time

	sessMu   sync.Mutex
	sessions map[string]*sessionEntry
	dead     map[string]time.Time
}

func (s *relayServer) allowIP(bucket, ip string, limitPerMin int) bool {
	now := time.Now()
	cutoff := now.Add(-time.Minute)
	key := bucket + ":" + ip

	s.rateMu.Lock()
	defer s.rateMu.Unlock()

	if len(s.hits) > 4096 {
		for k, ts := range s.hits {
			if len(ts) == 0 || ts[len(ts)-1].Before(cutoff) {
				delete(s.hits, k)
			}
		}
	}
	list, exists := s.hits[key]
	if !exists && len(s.hits) >= maxRateBuckets {
		return false
	}
	i := 0
	for i < len(list) && list[i].Before(cutoff) {
		i++
	}
	list = list[i:]
	if len(list) >= limitPerMin {
		s.hits[key] = list
		return false
	}
	s.hits[key] = append(list, now)
	return true
}

func leadingZeroBits(hash [32]byte) int {
	n := 0
	for _, b := range hash {
		if b == 0 {
			n += 8
		} else {
			n += bits.LeadingZeros8(b)
			break
		}
	}
	return n
}

// verifyPow checks stateless header `X-Pow: <unix_ts>:<nonce>` against
// SHA256("philive:" + code + ":" + ts + ":" + nonce) having >= powBits leading zero bits.
func (s *relayServer) verifyPow(code, header string) bool {
	if s.powBits <= 0 {
		return true
	}
	tsStr, nonceStr, ok := strings.Cut(strings.TrimSpace(header), ":")
	if !ok || !isSafeToken(tsStr, 20) || !isSafeToken(nonceStr, 32) {
		return false
	}
	ts, err := strconv.ParseInt(tsStr, 10, 64)
	if err != nil {
		return false
	}
	diff := time.Now().Unix() - ts
	if diff < -90 || diff > 90 {
		return false
	}
	msg := "philive:" + code + ":" + tsStr + ":" + nonceStr
	sum := sha256.Sum256([]byte(msg))
	if leadingZeroBits(sum) < s.powBits {
		return false
	}

	// Reject replayed PoW solutions within the 180s acceptance window.
	now := time.Now()
	s.powMu.Lock()
	defer s.powMu.Unlock()
	if s.usedPow == nil {
		s.usedPow = make(map[string]time.Time)
	}
	if len(s.usedPow) > 4096 {
		cutoff := now.Add(-180 * time.Second)
		for k, seen := range s.usedPow {
			if seen.Before(cutoff) {
				delete(s.usedPow, k)
			}
		}
	}
	powKey := hex.EncodeToString(sum[:16])
	if seen, exists := s.usedPow[powKey]; exists && now.Sub(seen) < 180*time.Second {
		return false
	}
	if len(s.usedPow) >= maxRateBuckets {
		return false
	}
	s.usedPow[powKey] = now
	return true
}

func newNonce() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	b[6] = (b[6] & 0x0f) | 0x40
	b[8] = (b[8] & 0x3f) | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:16])
}

func parseTrustedProxies(raw string) []*net.IPNet {
	if strings.TrimSpace(raw) == "" {
		raw = "127.0.0.1/8,::1/128"
	}
	var out []*net.IPNet
	for _, part := range strings.Split(raw, ",") {
		p := strings.TrimSpace(part)
		if p == "" {
			continue
		}
		if !strings.Contains(p, "/") {
			ip := net.ParseIP(p)
			if ip == nil {
				continue
			}
			if ip.To4() != nil {
				p += "/32"
			} else {
				p += "/128"
			}
		}
		if _, ipNet, err := net.ParseCIDR(p); err == nil {
			out = append(out, ipNet)
		}
	}
	return out
}

func (s *relayServer) isTrustedProxy(ip net.IP) bool {
	if ip == nil {
		return false
	}
	for _, n := range s.trustedProxies {
		if n.Contains(ip) {
			return true
		}
	}
	return false
}

// clientIP extracts the real client IP while preventing upstream header spoofing:
// 1. Only trusts proxy headers if RemoteAddr is in trustedProxies (default: loopback).
// 2. Prefers X-Real-IP (overwritten by Nginx `proxy_set_header X-Real-IP $remote_addr`).
// 3. Falls back to rightmost untrusted IP in X-Forwarded-For (never leftmost, which clients can forge).
func (s *relayServer) clientIP(r *http.Request) string {
	remoteHost, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		remoteHost = r.RemoteAddr
	}
	remoteIP := net.ParseIP(strings.TrimSpace(remoteHost))
	if !s.isTrustedProxy(remoteIP) {
		return remoteHost
	}

	if xri := strings.TrimSpace(r.Header.Get("X-Real-IP")); xri != "" {
		if ip := net.ParseIP(xri); ip != nil && !s.isTrustedProxy(ip) {
			return ip.String()
		}
	}

	if xff := r.Header.Get("X-Forwarded-For"); xff != "" {
		parts := strings.Split(xff, ",")
		for i := len(parts) - 1; i >= 0; i-- {
			cand := strings.TrimSpace(parts[i])
			ip := net.ParseIP(cand)
			if ip == nil {
				break
			}
			if !s.isTrustedProxy(ip) {
				return ip.String()
			}
		}
	}

	return remoteHost
}

func writeJSON(w http.ResponseWriter, status int, body []byte) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	_, _ = w.Write(body)
}

func (s *relayServer) forwardSigned(ctx context.Context, path string, payload any) (int, []byte) {
	body, err := json.Marshal(payload)
	if err != nil {
		return http.StatusInternalServerError, []byte(`{"code":-500,"message":"marshal error"}`)
	}
	md5Sum := md5.Sum(body)
	md5Hex := hex.EncodeToString(md5Sum[:])
	ts := strconv.FormatInt(time.Now().Unix(), 10)
	nonce := newNonce()

	canonical := fmt.Sprintf(
		"x-bili-accesskeyid:%s\nx-bili-content-md5:%s\nx-bili-signature-method:HMAC-SHA256\nx-bili-signature-nonce:%s\nx-bili-signature-version:1.0\nx-bili-timestamp:%s",
		s.accessKeyID, md5Hex, nonce, ts,
	)
	mac := hmac.New(sha256.New, []byte(s.accessKeySecret))
	mac.Write([]byte(canonical))
	sig := hex.EncodeToString(mac.Sum(nil))

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.apiBase+path, bytes.NewReader(body))
	if err != nil {
		return http.StatusBadGateway, []byte(`{"code":-502,"message":"request build failed"}`)
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("x-bili-accesskeyid", s.accessKeyID)
	req.Header.Set("x-bili-content-md5", md5Hex)
	req.Header.Set("x-bili-signature-method", "HMAC-SHA256")
	req.Header.Set("x-bili-signature-nonce", nonce)
	req.Header.Set("x-bili-signature-version", "1.0")
	req.Header.Set("x-bili-timestamp", ts)
	req.Header.Set("Authorization", sig)

	resp, err := s.client.Do(req)
	if err != nil {
		msg, _ := json.Marshal(map[string]any{"code": -502, "message": "upstream error: " + err.Error()})
		return http.StatusBadGateway, msg
	}
	defer resp.Body.Close()
	respBody, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	return resp.StatusCode, respBody
}

func isSafeToken(s string, maxLen int) bool {
	if len(s) == 0 || len(s) > maxLen {
		return false
	}
	for i := 0; i < len(s); i++ {
		c := s[i]
		if !((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '_') {
			return false
		}
	}
	return true
}

func sanitizeDisplay(s string) string {
	return strings.Map(func(r rune) rune {
		if unicode.IsControl(r) {
			return -1
		}
		return r
	}, s)
}

func (s *relayServer) readPlainTextBody(w http.ResponseWriter, r *http.Request, bucket string, limitPerMin int) (string, bool) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, []byte(`{"code":-405,"message":"method not allowed"}`))
		return "", false
	}
	if s.relayToken != "" {
		provided := strings.TrimSpace(r.Header.Get("X-PhiLive-Relay-Token"))
		pHash := sha256.Sum256([]byte(provided))
		eHash := sha256.Sum256([]byte(s.relayToken))
		if subtle.ConstantTimeCompare(pHash[:], eHash[:]) != 1 {
			writeJSON(w, http.StatusUnauthorized, []byte(`{"code":-401,"message":"invalid relay token"}`))
			return "", false
		}
	}
	if !s.allowIP(bucket, s.clientIP(r), limitPerMin) {
		writeJSON(w, http.StatusTooManyRequests, []byte(`{"code":-429,"message":"rate limit exceeded"}`))
		return "", false
	}
	raw, err := io.ReadAll(io.LimitReader(r.Body, maxBodyBytes+1))
	if err != nil || len(raw) == 0 || len(raw) > maxBodyBytes {
		writeJSON(w, http.StatusBadRequest, []byte(`{"code":4000,"message":"invalid body"}`))
		return "", false
	}
	val := strings.TrimSpace(string(raw))
	if !isSafeToken(val, 64) {
		writeJSON(w, http.StatusBadRequest, []byte(`{"code":4000,"message":"invalid token"}`))
		return "", false
	}
	return val, true
}

func (s *relayServer) runBatchHeartbeatLoop(ctx context.Context) {
	ticker := time.NewTicker(batchHBInterval)
	defer ticker.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			now := time.Now()
			type expiredSession struct {
				gid string
				ent *sessionEntry
			}
			var expired []expiredSession
			var active []string

			s.sessMu.Lock()
			for gid, deadAt := range s.dead {
				if now.Sub(deadAt) > deadTTL {
					delete(s.dead, gid)
				}
			}
			for gid, ent := range s.sessions {
				if now.Sub(ent.lastSeen) > clientStaleTimeout {
					expired = append(expired, expiredSession{gid: gid, ent: ent})
					delete(s.sessions, gid)
					s.dead[gid] = now
				} else {
					active = append(active, gid)
				}
			}
			remaining := len(s.sessions)
			s.sessMu.Unlock()

			// Cleanly close expired sessions so crashed clients don't lock rooms
			for _, ex := range expired {
				s.logger.Info("session_end",
					"reason", "stale",
					"room_id", ex.ent.roomID,
					"uname", ex.ent.uname,
					"game_id", ex.gid,
					"duration_s", int64(now.Sub(ex.ent.startedAt).Seconds()),
					"active", remaining,
				)
				endCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
				_, _ = s.forwardSigned(endCtx, "/v2/app/end", map[string]any{
					"app_id":  s.appID,
					"game_id": ex.gid,
				})
				cancel()
			}

			// Batch heartbeat all active sessions (chunks of 200 per Bilibili spec)
			for i := 0; i < len(active); i += 200 {
				end := i + 200
				if end > len(active) {
					end = len(active)
				}
				chunk := active[i:end]
				hbCtx, cancel := context.WithTimeout(ctx, 10*time.Second)
				status, resp := s.forwardSigned(hbCtx, "/v2/app/batchHeartbeat", map[string]any{
					"game_ids": chunk,
				})
				cancel()
				if status != http.StatusOK {
					s.logger.Warn("batch_heartbeat_error", "status", status, "count", len(chunk))
					continue
				}
				var parsed struct {
					Code int `json:"code"`
					Data struct {
						FailedGameIDs []string `json:"failed_game_ids"`
					} `json:"data"`
				}
				if json.Unmarshal(resp, &parsed) == nil && len(parsed.Data.FailedGameIDs) > 0 {
					var dropped []expiredSession
					s.sessMu.Lock()
					for _, fgid := range parsed.Data.FailedGameIDs {
						if ent, ok := s.sessions[fgid]; ok {
							dropped = append(dropped, expiredSession{gid: fgid, ent: ent})
							delete(s.sessions, fgid)
						}
						s.dead[fgid] = time.Now()
					}
					rem := len(s.sessions)
					s.sessMu.Unlock()
					for _, d := range dropped {
						s.logger.Info("session_end",
							"reason", "batch_failed",
							"room_id", d.ent.roomID,
							"uname", d.ent.uname,
							"game_id", d.gid,
							"duration_s", int64(time.Since(d.ent.startedAt).Seconds()),
							"active", rem,
						)
					}
				}
			}
		}
	}
}

func (s *relayServer) endAllActiveSessions() {
	s.sessMu.Lock()
	snapshot := make(map[string]*sessionEntry, len(s.sessions))
	for gid, ent := range s.sessions {
		snapshot[gid] = ent
	}
	s.sessions = make(map[string]*sessionEntry)
	s.sessMu.Unlock()

	for gid, ent := range snapshot {
		s.logger.Info("session_end",
			"reason", "shutdown",
			"room_id", ent.roomID,
			"uname", ent.uname,
			"game_id", gid,
			"duration_s", int64(time.Since(ent.startedAt).Seconds()),
			"active", 0,
		)
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		_, _ = s.forwardSigned(ctx, "/v2/app/end", map[string]any{
			"app_id":  s.appID,
			"game_id": gid,
		})
		cancel()
	}
}

func displayWidth(s string) int {
	w := 0
	for _, r := range s {
		if unicode.Is(unicode.Han, r) || unicode.Is(unicode.Hiragana, r) ||
			unicode.Is(unicode.Katakana, r) || unicode.Is(unicode.Hangul, r) ||
			(r >= 0xFF00 && r <= 0xFFEF) || (r >= 0x3000 && r <= 0x303F) {
			w += 2
		} else {
			w++
		}
	}
	return w
}

func padRightDisplay(s string, target int) string {
	w := displayWidth(s)
	if w >= target {
		return s
	}
	return s + strings.Repeat(" ", target-w)
}

func formatDurationShort(d time.Duration) string {
	if d < 0 {
		d = 0
	}
	sec := int64(d.Seconds())
	h := sec / 3600
	m := (sec % 3600) / 60
	s := sec % 60
	if h > 0 {
		return fmt.Sprintf("%02d:%02d:%02d", h, m, s)
	}
	return fmt.Sprintf("%02d:%02d", m, s)
}

func (s *relayServer) renderActiveRoomsText() string {
	now := time.Now()
	type row struct {
		gid string
		ent sessionEntry
	}

	s.sessMu.Lock()
	rows := make([]row, 0, len(s.sessions))
	for gid, ent := range s.sessions {
		rows = append(rows, row{gid: gid, ent: *ent})
	}
	s.sessMu.Unlock()

	sort.Slice(rows, func(i, j int) bool {
		return rows[i].ent.startedAt.Before(rows[j].ent.startedAt)
	})

	var b strings.Builder
	fmt.Fprintf(&b, "PhiLive Active Rooms: %d  (/philivenow cached: %d)\n", len(rows), s.cachedActive.Load())
	if len(rows) == 0 {
		b.WriteString("(no active rooms)\n")
		return b.String()
	}

	b.WriteByte('\n')
	roomW, nameW, upW, idleW := 10, 18, 10, 8
	for _, r := range rows {
		if w := len(strconv.FormatInt(r.ent.roomID, 10)); w+2 > roomW {
			roomW = w + 2
		}
		if w := displayWidth(sanitizeDisplay(r.ent.uname)); w+2 > nameW {
			nameW = w + 2
		}
	}

	b.WriteString(padRightDisplay("ROOM_ID", roomW))
	b.WriteString(padRightDisplay("UNAME", nameW))
	b.WriteString(padRightDisplay("UPTIME", upW))
	b.WriteString(padRightDisplay("IDLE", idleW))
	b.WriteString("GAME_ID\n")

	for _, r := range rows {
		roomStr := strconv.FormatInt(r.ent.roomID, 10)
		uname := sanitizeDisplay(r.ent.uname)
		if uname == "" {
			uname = "-"
		}
		upStr := formatDurationShort(now.Sub(r.ent.startedAt))
		idleStr := fmt.Sprintf("%ds", int64(now.Sub(r.ent.lastSeen).Seconds()))
		b.WriteString(padRightDisplay(roomStr, roomW))
		b.WriteString(padRightDisplay(uname, nameW))
		b.WriteString(padRightDisplay(upStr, upW))
		b.WriteString(padRightDisplay(idleStr, idleW))
		b.WriteString(sanitizeDisplay(r.gid))
		b.WriteByte('\n')
	}
	return b.String()
}

func envOrDefault(key, def string) string {
	if v := strings.TrimSpace(os.Getenv(key)); v != "" {
		return v
	}
	v := strings.TrimSpace(def)
	if v == "" {
		log.Fatalf("missing required env: %s", key)
	}
	return v
}

func envInt(key string, def int) int {
	if v := strings.TrimSpace(os.Getenv(key)); v != "" {
		if n, err := strconv.Atoi(v); err == nil {
			return n
		}
	}
	return def
}

type compactLogHandler struct {
	mu  sync.Mutex
	out io.Writer
}

func (h *compactLogHandler) Enabled(_ context.Context, level slog.Level) bool {
	return level >= slog.LevelInfo
}

func needsLogQuote(val string) bool {
	if val == "" {
		return true
	}
	for _, r := range val {
		if r == ' ' || r == '"' || r == '=' || unicode.IsControl(r) {
			return true
		}
	}
	return false
}

func (h *compactLogHandler) Handle(_ context.Context, r slog.Record) error {
	var b strings.Builder
	b.WriteString(r.Time.Format("2006-01-02 15:04:05"))
	b.WriteByte(' ')
	b.WriteString(padRightDisplay(r.Level.String(), 5))
	b.WriteByte(' ')
	b.WriteString(padRightDisplay(r.Message, 18))
	r.Attrs(func(a slog.Attr) bool {
		b.WriteByte(' ')
		b.WriteString(a.Key)
		b.WriteByte('=')
		val := a.Value.String()
		if needsLogQuote(val) {
			b.WriteString(strconv.Quote(val))
		} else {
			b.WriteString(val)
		}
		return true
	})
	b.WriteByte('\n')

	h.mu.Lock()
	_, err := io.WriteString(h.out, b.String())
	h.mu.Unlock()
	return err
}

func (h *compactLogHandler) WithAttrs(_ []slog.Attr) slog.Handler { return h }
func (h *compactLogHandler) WithGroup(_ string) slog.Handler      { return h }

func initLogger() (*slog.Logger, func()) {
	var out io.Writer = os.Stdout
	var closer func() = func() {}
	if logPath := strings.TrimSpace(os.Getenv("RELAY_LOG_FILE")); logPath != "" {
		f, err := os.OpenFile(logPath, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o640)
		if err != nil {
			log.Fatalf("open RELAY_LOG_FILE %q: %v", logPath, err)
		}
		out = io.MultiWriter(os.Stdout, f)
		closer = func() { _ = f.Close() }
	}
	return slog.New(&compactLogHandler{out: out}), closer
}

func main() {
	logger, closeLog := initLogger()
	defer closeLog()

	appID, err := strconv.ParseInt(envOrDefault("BILI_APP_ID", defaultAppID), 10, 64)
	if err != nil {
		log.Fatalf("invalid BILI_APP_ID: %v", err)
	}
	bind := strings.TrimSpace(os.Getenv("RELAY_BIND"))
	if bind == "" {
		bind = "127.0.0.1:29490"
	}
	adminBind := strings.TrimSpace(os.Getenv("ADMIN_BIND"))
	if adminBind == "" {
		adminBind = "127.0.0.1:29491"
	}
	apiBase := strings.TrimRight(strings.TrimSpace(os.Getenv("BILI_API_BASE")), "/")
	if apiBase == "" {
		apiBase = defaultAPIBase
	}

	srv := &relayServer{
		accessKeyID:     envOrDefault("BILI_ACCESS_KEY_ID", defaultAccessKeyID),
		accessKeySecret: envOrDefault("BILI_ACCESS_KEY_SECRET", defaultAccessKeySecret),
		appID:           appID,
		apiBase:         apiBase,
		relayToken:      strings.TrimSpace(os.Getenv("RELAY_TOKEN")),
		powBits:         envInt("POW_BITS", defaultPowBits),
		maxSessions:     envInt("MAX_SESSIONS", defaultMaxSessions),
		trustedProxies:  parseTrustedProxies(os.Getenv("TRUSTED_PROXIES")),
		client:          &http.Client{Timeout: 12 * time.Second},
		logger:          logger,
		hits:            make(map[string][]time.Time),
		sessions:        make(map[string]*sessionEntry),
		dead:            make(map[string]time.Time),
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		srv.sessMu.Lock()
		n := len(srv.sessions)
		srv.sessMu.Unlock()
		srv.cachedActive.Store(int64(n))
		writeJSON(w, http.StatusOK, []byte(fmt.Sprintf(`{"ok":true,"active_sessions":%d}`, n)))
	})

	// GET /philivenow: lock-free plain integer refreshed on /health
	mux.HandleFunc("/philivenow", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.WriteHeader(http.StatusOK)
		_, _ = io.WriteString(w, strconv.FormatInt(srv.cachedActive.Load(), 10))
	})

	// POST /s: body = raw anchor code, header X-Pow: <ts>:<nonce>
	mux.HandleFunc("/s", func(w http.ResponseWriter, r *http.Request) {
		code, ok := srv.readPlainTextBody(w, r, "s", 5)
		if !ok {
			return
		}
		if len(code) > 64 {
			writeJSON(w, http.StatusBadRequest, []byte(`{"code":4000,"message":"invalid code"}`))
			return
		}
		if !srv.verifyPow(code, r.Header.Get("X-Pow")) {
			srv.logger.Warn("pow_failed", "ip", srv.clientIP(r))
			writeJSON(w, http.StatusForbidden, []byte(`{"code":-403,"message":"invalid pow"}`))
			return
		}

		srv.sessMu.Lock()
		cur := len(srv.sessions)
		srv.sessMu.Unlock()
		if cur >= srv.maxSessions {
			srv.logger.Warn("capacity_reached", "active", cur, "max", srv.maxSessions)
			writeJSON(w, http.StatusServiceUnavailable, []byte(`{"code":-503,"message":"relay capacity reached"}`))
			return
		}

		status, resp := srv.forwardSigned(r.Context(), "/v2/app/start", map[string]any{
			"code":   code,
			"app_id": srv.appID,
		})
		if status == http.StatusOK {
			var parsed struct {
				Code int `json:"code"`
				Data struct {
					GameInfo struct {
						GameID string `json:"game_id"`
					} `json:"game_info"`
					AnchorInfo struct {
						RoomID int64  `json:"room_id"`
						UID    int64  `json:"uid"`
						Uname  string `json:"uname"`
					} `json:"anchor_info"`
				} `json:"data"`
			}
			if json.Unmarshal(resp, &parsed) == nil && parsed.Code == 0 && parsed.Data.GameInfo.GameID != "" {
				gid := parsed.Data.GameInfo.GameID
				now := time.Now()
				srv.sessMu.Lock()
				delete(srv.dead, gid)
				srv.sessions[gid] = &sessionEntry{
					roomID:    parsed.Data.AnchorInfo.RoomID,
					uid:       parsed.Data.AnchorInfo.UID,
					uname:     parsed.Data.AnchorInfo.Uname,
					startedAt: now,
					lastSeen:  now,
				}
				activeCount := len(srv.sessions)
				srv.sessMu.Unlock()
				srv.logger.Info("session_start",
					"room_id", parsed.Data.AnchorInfo.RoomID,
					"uid", parsed.Data.AnchorInfo.UID,
					"uname", parsed.Data.AnchorInfo.Uname,
					"game_id", gid,
					"ip", srv.clientIP(r),
					"active", activeCount,
				)
			}
		}
		writeJSON(w, status, resp)
	})

	// POST /h: body = raw game_id (zero outbound Bilibili call; checks active map)
	mux.HandleFunc("/h", func(w http.ResponseWriter, r *http.Request) {
		gid, ok := srv.readPlainTextBody(w, r, "h", 6)
		if !ok {
			return
		}
		srv.sessMu.Lock()
		ent, alive := srv.sessions[gid]
		if alive {
			ent.lastSeen = time.Now()
		}
		srv.sessMu.Unlock()
		if !alive {
			writeJSON(w, http.StatusOK, []byte(`{"code":7003,"message":"session expired or not found"}`))
			return
		}
		writeJSON(w, http.StatusOK, []byte(`{"code":0,"message":""}`))
	})

	// POST /e: body = raw game_id (only forwards /v2/app/end for registered sessions)
	mux.HandleFunc("/e", func(w http.ResponseWriter, r *http.Request) {
		gid, ok := srv.readPlainTextBody(w, r, "e", 5)
		if !ok {
			return
		}
		srv.sessMu.Lock()
		ent, existed := srv.sessions[gid]
		if existed {
			delete(srv.sessions, gid)
			srv.dead[gid] = time.Now()
		}
		activeCount := len(srv.sessions)
		srv.sessMu.Unlock()
		if !existed {
			writeJSON(w, http.StatusOK, []byte(`{"code":0,"message":""}`))
			return
		}
		srv.logger.Info("session_end",
			"reason", "client",
			"room_id", ent.roomID,
			"uname", ent.uname,
			"game_id", gid,
			"duration_s", int64(time.Since(ent.startedAt).Seconds()),
			"active", activeCount,
		)
		status, resp := srv.forwardSigned(r.Context(), "/v2/app/end", map[string]any{
			"app_id":  srv.appID,
			"game_id": gid,
		})
		writeJSON(w, status, resp)
	})

	adminMux := http.NewServeMux()
	adminMux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.WriteHeader(http.StatusOK)
		_, _ = io.WriteString(w, srv.renderActiveRoomsText())
	})

	httpServer := &http.Server{
		Addr:              bind,
		Handler:           mux,
		ReadHeaderTimeout: 5 * time.Second,
		WriteTimeout:      15 * time.Second,
		IdleTimeout:       60 * time.Second,
	}
	adminServer := &http.Server{
		Addr:              adminBind,
		Handler:           adminMux,
		ReadHeaderTimeout: 5 * time.Second,
		WriteTimeout:      10 * time.Second,
		IdleTimeout:       30 * time.Second,
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	go srv.runBatchHeartbeatLoop(ctx)

	go func() {
		srv.logger.Info("server_start",
			"bind", bind,
			"admin_bind", adminBind,
			"app_id", srv.appID,
			"pow_bits", srv.powBits,
			"max_sessions", srv.maxSessions,
		)
		if err := httpServer.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			log.Fatalf("server error: %v", err)
		}
	}()

	go func() {
		if err := adminServer.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			srv.logger.Error("admin_server_error", "bind", adminBind, "error", err.Error())
		}
	}()

	<-ctx.Done()
	shutdownCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_ = adminServer.Shutdown(shutdownCtx)
	_ = httpServer.Shutdown(shutdownCtx)
	srv.endAllActiveSessions()
	srv.logger.Info("server_stop")
}
