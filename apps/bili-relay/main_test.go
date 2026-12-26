package main

import (
	"crypto/sha256"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"
	"time"
)

func solvePowForTest(code string, ts int64, bits int) string {
	tsStr := strconv.FormatInt(ts, 10)
	prefix := fmt.Sprintf("philive:%s:%s:", code, tsStr)
	for n := uint64(0); ; n++ {
		nonce := strconv.FormatUint(n, 36)
		sum := sha256.Sum256([]byte(prefix + nonce))
		if leadingZeroBits(sum) >= bits {
			return tsStr + ":" + nonce
		}
	}
}

func TestIsSafeToken(t *testing.T) {
	valid := []string{"ABC123xyz", "code_01-99", strings.Repeat("a", 64)}
	for _, v := range valid {
		if !isSafeToken(v, 64) {
			t.Fatalf("expected %q to be valid", v)
		}
	}
	invalid := []string{
		"",
		strings.Repeat("a", 65),
		"abc def",
		"abc\ndef",
		"abc\x1b[31m",
		"../etc/passwd",
		`{"code":"123"}`,
		"中文",
	}
	for _, v := range invalid {
		if isSafeToken(v, 64) {
			t.Fatalf("expected %q to be rejected", v)
		}
	}
}

func TestSanitizeDisplayAndLogQuoting(t *testing.T) {
	dirty := "主播\x1b[31m名字\r\n测试\x00"
	clean := sanitizeDisplay(dirty)
	if clean != "主播[31m名字测试" {
		t.Fatalf("unexpected sanitized string: %q", clean)
	}
	if !needsLogQuote(dirty) {
		t.Fatal("control chars must trigger quoting in log handler")
	}
	if needsLogQuote("simple_token-123") {
		t.Fatal("plain token should not need quoting")
	}
	padded := padRightDisplay("主播A", 10)
	if displayWidth(padded) != 10 {
		t.Fatalf("expected display width 10, got %d (%q)", displayWidth(padded), padded)
	}
}

func TestClientIPAntiSpoofing(t *testing.T) {
	srv := &relayServer{
		trustedProxies: parseTrustedProxies("127.0.0.1/8,::1/128,10.0.0.0/8"),
	}

	// 1. Direct untrusted connection forging X-Real-IP and X-Forwarded-For -> must ignore headers
	r1 := httptest.NewRequest(http.MethodPost, "/s", nil)
	r1.RemoteAddr = "203.0.113.50:54321"
	r1.Header.Set("X-Real-IP", "1.2.3.4")
	r1.Header.Set("X-Forwarded-For", "5.6.7.8")
	if got := srv.clientIP(r1); got != "203.0.113.50" {
		t.Fatalf("untrusted peer spoofed IP: got %s", got)
	}

	// 2. Trusted Nginx loopback with X-Real-IP -> uses X-Real-IP
	r2 := httptest.NewRequest(http.MethodPost, "/s", nil)
	r2.RemoteAddr = "127.0.0.1:41234"
	r2.Header.Set("X-Real-IP", "198.51.100.77")
	r2.Header.Set("X-Forwarded-For", "1.1.1.1, 198.51.100.77")
	if got := srv.clientIP(r2); got != "198.51.100.77" {
		t.Fatalf("expected 198.51.100.77, got %s", got)
	}

	// 3. Trusted proxy without X-Real-IP, attacker forged leftmost XFF -> must pick rightmost non-trusted IP
	r3 := httptest.NewRequest(http.MethodPost, "/s", nil)
	r3.RemoteAddr = "127.0.0.1:41234"
	r3.Header.Set("X-Forwarded-For", "9.9.9.9, 8.8.4.4, 198.51.100.88, 10.0.0.2")
	if got := srv.clientIP(r3); got != "198.51.100.88" {
		t.Fatalf("expected rightmost untrusted 198.51.100.88, got %s", got)
	}
}

func TestStatelessPoW(t *testing.T) {
	srv := &relayServer{powBits: 12}
	now := time.Now().Unix()
	hdr := solvePowForTest("ANCHORCODE1", now, 12)
	if !srv.verifyPow("ANCHORCODE1", hdr) {
		t.Fatal("valid PoW rejected")
	}
	if srv.verifyPow("DIFFERENTCODE", hdr) {
		t.Fatal("PoW bound to wrong code must fail")
	}
	expiredHdr := solvePowForTest("ANCHORCODE1", now-120, 12)
	if srv.verifyPow("ANCHORCODE1", expiredHdr) {
		t.Fatal("expired PoW timestamp must fail")
	}
	if srv.verifyPow("ANCHORCODE1", "badheader") {
		t.Fatal("malformed PoW header must fail")
	}
}

func TestRateLimiterEnforcement(t *testing.T) {
	srv := &relayServer{
		hits: make(map[string][]time.Time),
	}
	for i := 0; i < 5; i++ {
		if !srv.allowIP("s", "198.51.100.9", 5) {
			t.Fatalf("request %d should pass", i+1)
		}
	}
	if srv.allowIP("s", "198.51.100.9", 5) {
		t.Fatal("6th request within 1 min must be rate-limited")
	}
	if !srv.allowIP("h", "198.51.100.9", 6) {
		t.Fatal("separate bucket 'h' should remain independent")
	}
}

func TestRelayEndToEndAndPhiliveNowCache(t *testing.T) {
	// Mock upstream Bilibili Open Platform API
	bili := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") == "" || r.Header.Get("x-bili-accesskeyid") != "test_ak" {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		switch r.URL.Path {
		case "/v2/app/start":
			_, _ = io.WriteString(w, `{"code":0,"message":"0","data":{"game_info":{"game_id":"GAME_ABC_123"},"anchor_info":{"room_id":223344,"uid":9988,"uname":"测试主播"}}}`)
		case "/v2/app/end":
			_, _ = io.WriteString(w, `{"code":0,"message":"0","data":{}}`)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer bili.Close()

	srv := &relayServer{
		accessKeyID:     "test_ak",
		accessKeySecret: "test_sk",
		appID:           1800340330838,
		apiBase:         bili.URL,
		powBits:         10,
		maxSessions:     200,
		trustedProxies:  parseTrustedProxies("127.0.0.1/8"),
		client:          bili.Client(),
		logger:          slog.New(&compactLogHandler{out: io.Discard}),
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
	mux.HandleFunc("/philivenow", func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
		_, _ = io.WriteString(w, strconv.FormatInt(srv.cachedActive.Load(), 10))
	})
	mux.HandleFunc("/s", func(w http.ResponseWriter, r *http.Request) {
		code, ok := srv.readPlainTextBody(w, r, "s", 5)
		if !ok {
			return
		}
		if !srv.verifyPow(code, r.Header.Get("X-Pow")) {
			writeJSON(w, http.StatusForbidden, []byte(`{"code":-403}`))
			return
		}
		status, resp := srv.forwardSigned(r.Context(), "/v2/app/start", map[string]any{"code": code, "app_id": srv.appID})
		now := time.Now()
		srv.sessMu.Lock()
		srv.sessions["GAME_ABC_123"] = &sessionEntry{roomID: 223344, uid: 9988, uname: "测试主播", startedAt: now, lastSeen: now}
		srv.sessMu.Unlock()
		writeJSON(w, status, resp)
	})
	mux.HandleFunc("/h", func(w http.ResponseWriter, r *http.Request) {
		gid, ok := srv.readPlainTextBody(w, r, "h", 6)
		if !ok {
			return
		}
		srv.sessMu.Lock()
		_, alive := srv.sessions[gid]
		srv.sessMu.Unlock()
		if !alive {
			writeJSON(w, http.StatusOK, []byte(`{"code":7003}`))
			return
		}
		writeJSON(w, http.StatusOK, []byte(`{"code":0}`))
	})
	mux.HandleFunc("/e", func(w http.ResponseWriter, r *http.Request) {
		gid, ok := srv.readPlainTextBody(w, r, "e", 5)
		if !ok {
			return
		}
		srv.sessMu.Lock()
		delete(srv.sessions, gid)
		srv.sessMu.Unlock()
		status, resp := srv.forwardSigned(r.Context(), "/v2/app/end", map[string]any{"app_id": srv.appID, "game_id": gid})
		writeJSON(w, status, resp)
	})

	relay := httptest.NewServer(mux)
	defer relay.Close()

	// 1. Start session with valid PoW
	reqS, _ := http.NewRequest(http.MethodPost, relay.URL+"/s", strings.NewReader("CODE12345"))
	reqS.Header.Set("X-Pow", solvePowForTest("CODE12345", time.Now().Unix(), 10))
	respS, err := http.DefaultClient.Do(reqS)
	if err != nil || respS.StatusCode != 200 {
		t.Fatalf("POST /s failed: status=%v err=%v", respS, err)
	}
	respS.Body.Close()

	// 2. /philivenow stays cached at 0 until /health refreshes it
	resNow0, _ := http.Get(relay.URL + "/philivenow")
	b0, _ := io.ReadAll(resNow0.Body)
	resNow0.Body.Close()
	if string(b0) != "0" {
		t.Fatalf("expected initial cached /philivenow=0, got %q", string(b0))
	}

	resH, _ := http.Get(relay.URL + "/health")
	resH.Body.Close()

	resNow1, _ := http.Get(relay.URL + "/philivenow")
	b1, _ := io.ReadAll(resNow1.Body)
	resNow1.Body.Close()
	if string(b1) != "1" {
		t.Fatalf("expected refreshed /philivenow=1, got %q", string(b1))
	}

	// 3. Loopback table rendering contains room_id and uname
	tbl := srv.renderActiveRoomsText()
	if !strings.Contains(tbl, "223344") || !strings.Contains(tbl, "测试主播") {
		t.Fatalf("active rooms table missing room details:\n%s", tbl)
	}

	// 4. Local heartbeat returns 0; after /e returns 7003
	resHB, _ := http.Post(relay.URL+"/h", "text/plain", strings.NewReader("GAME_ABC_123"))
	hbBody, _ := io.ReadAll(resHB.Body)
	resHB.Body.Close()
	if !strings.Contains(string(hbBody), `"code":0`) {
		t.Fatalf("expected heartbeat code 0, got %s", hbBody)
	}

	resEnd, _ := http.Post(relay.URL+"/e", "text/plain", strings.NewReader("GAME_ABC_123"))
	resEnd.Body.Close()

	resHB2, _ := http.Post(relay.URL+"/h", "text/plain", strings.NewReader("GAME_ABC_123"))
	hbBody2, _ := io.ReadAll(resHB2.Body)
	resHB2.Body.Close()
	if !strings.Contains(string(hbBody2), `"code":7003`) {
		t.Fatalf("expected expired heartbeat code 7003, got %s", hbBody2)
	}
}
