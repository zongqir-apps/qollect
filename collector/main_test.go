package main

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"
)

func TestNormalizeTruncatesByUnicodeCharacters(t *testing.T) {
	c := &collector{cfg: config{MaxTextChars: 3, PreviewChars: 2}}
	event, err := c.normalize(incomingEvent{
		EventID:     "event-1",
		ContentType: "text/plain",
		Content:     "你a好世界",
	})
	if err != nil {
		t.Fatalf("normalize returned error: %v", err)
	}
	if event.Content != "你a" {
		t.Fatalf("unexpected preview %q", event.Content)
	}
	if event.OriginalChars != 5 || !event.Truncated {
		t.Fatalf("unexpected truncation metadata: %+v", event)
	}
}

func TestNormalizeKeepsShortText(t *testing.T) {
	c := &collector{cfg: config{MaxTextChars: 20, PreviewChars: 2}}
	event, err := c.normalize(incomingEvent{ContentType: "text", Content: "hello"})
	if err != nil {
		t.Fatalf("normalize returned error: %v", err)
	}
	if event.Content != "hello" || event.Truncated {
		t.Fatalf("short text was changed: %+v", event)
	}
	if len(strings.TrimSpace(event.ContentSHA256)) == 0 {
		t.Fatal("content hash is missing")
	}
}

func TestNormalizeStoresAITags(t *testing.T) {
	c := &collector{cfg: config{MaxTextChars: 20, PreviewChars: 2}}
	event, err := c.normalize(incomingEvent{
		ContentType: "text",
		Content:     "hello",
		AITags:      []string{" Rust ", "", "analysis"},
	})
	if err != nil {
		t.Fatalf("normalize returned error: %v", err)
	}
	if got, want := strings.Join(event.AITags, ","), "Rust,analysis"; got != want {
		t.Fatalf("unexpected AI tags %q", got)
	}
}

func TestNormalizeRejectsNonTextContent(t *testing.T) {
	c := &collector{cfg: config{MaxTextChars: 20, PreviewChars: 2}}
	if _, err := c.normalize(incomingEvent{ContentType: "image/png", Content: "ignored"}); err == nil {
		t.Fatal("expected image content to be rejected")
	}
}

func TestRateLimitRunsBeforeAuthAndPrunesIdleIPs(t *testing.T) {
	c := newCollector(config{
		Token:        "secret-token-12345",
		MaxTextChars: 200,
		PreviewChars: 50,
		Location:     time.UTC,
	})
	for i := 0; i < maxRatePerMinute; i++ {
		req := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(`{}`))
		req.RemoteAddr = "198.51.100.9:12345"
		rec := httptest.NewRecorder()
		c.handleEvent(rec, req)
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("request %d expected 401 before limit, got %d", i, rec.Code)
		}
	}

	req := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(`{}`))
	req.RemoteAddr = "198.51.100.9:12345"
	rec := httptest.NewRecorder()
	c.handleEvent(rec, req)
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("expected 429 when rate limited, got %d", rec.Code)
	}

	c.pruneRateTable(time.Now().Add(2 * time.Minute))
	c.rateMu.Lock()
	remaining := len(c.rate)
	c.rateMu.Unlock()
	if remaining != 0 {
		t.Fatalf("expected idle IP buckets to be pruned, got %d remaining", remaining)
	}
}

func TestClientIPTrustsForwardedHeadersOnlyFromTrustedProxies(t *testing.T) {
	directReq := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", nil)
	directReq.RemoteAddr = "203.0.113.55:44321"
	directReq.Header.Set("X-Forwarded-For", "198.51.100.77")
	directReq.Header.Set("X-Real-IP", "198.51.100.88")
	if got := clientIP(directReq); got != "203.0.113.55" {
		t.Fatalf("direct public peer spoofed XFF: got %q, want 203.0.113.55", got)
	}

	proxyReq := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", nil)
	proxyReq.RemoteAddr = "127.0.0.1:51234"
	proxyReq.Header.Set("X-Forwarded-For", "198.51.100.1, 203.0.113.10")
	if got := clientIP(proxyReq); got != "203.0.113.10" {
		t.Fatalf("trusted proxy XFF not honored: got %q, want 203.0.113.10", got)
	}
}

func TestConstantTimeTokenAuthAndPlaceholderCheck(t *testing.T) {
	c := newCollector(config{Token: "my-super-long-token-xyz"})

	goodReq := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", nil)
	goodReq.Header.Set("Authorization", "Bearer my-super-long-token-xyz")
	if !c.authorized(goodReq) {
		t.Fatal("expected valid bearer token to authorize")
	}

	shortReq := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", nil)
	shortReq.Header.Set("Authorization", "Bearer short")
	if c.authorized(shortReq) {
		t.Fatal("expected wrong short token to fail")
	}

	if !isInsecurePlaceholderToken("change-me") {
		t.Fatal("expected change-me to be flagged as insecure placeholder")
	}
	if isInsecurePlaceholderToken("a-real-random-token-9f8e7d6c5b4a") {
		t.Fatal("unexpected rejection of real token")
	}
	if got := sanitizeLogValue("WeChat\r\nFAKE LOG ENTRY\t!"); strings.ContainsAny(got, "\r\n\t") {
		t.Fatalf("sanitizeLogValue failed to strip control characters: %q", got)
	}
}

func TestHealthzOptionalAuthAndEventDedupAnd413(t *testing.T) {
	c := newCollector(config{
		Token:          "secret-token-xyz",
		DataDir:        t.TempDir(),
		MaxTextChars:   200,
		PreviewChars:   50,
		MaxRequestSize: 128,
		Location:       time.UTC,
	})

	pubReq := httptest.NewRequest(http.MethodGet, "/healthz", nil)
	pubRec := httptest.NewRecorder()
	c.handleHealth(pubRec, pubReq)
	if pubRec.Code != http.StatusOK {
		t.Fatalf("expected 200 for public /healthz, got %d", pubRec.Code)
	}

	badAuthReq := httptest.NewRequest(http.MethodGet, "/healthz", nil)
	badAuthReq.Header.Set("Authorization", "Bearer wrong")
	badAuthRec := httptest.NewRecorder()
	c.handleHealth(badAuthRec, badAuthReq)
	if badAuthRec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for bad token on /healthz, got %d", badAuthRec.Code)
	}

	bigBody := `{"event_id":"big","content_type":"text","content":"` + strings.Repeat("a", 300) + `"}`
	bigReq := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(bigBody))
	bigReq.Header.Set("Authorization", "Bearer secret-token-xyz")
	bigRec := httptest.NewRecorder()
	c.handleEvent(bigRec, bigReq)
	if bigRec.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("expected 413 for oversized payload, got %d", bigRec.Code)
	}

	payload := `{"event_id":"dup-1","content_type":"text","content":"hello"}`
	req1 := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(payload))
	req1.Header.Set("Authorization", "Bearer secret-token-xyz")
	rec1 := httptest.NewRecorder()
	c.handleEvent(rec1, req1)
	if rec1.Code != http.StatusAccepted {
		t.Fatalf("expected 202 for first event, got %d", rec1.Code)
	}

	req2 := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(payload))
	req2.Header.Set("Authorization", "Bearer secret-token-xyz")
	rec2 := httptest.NewRecorder()
	c.handleEvent(rec2, req2)
	if rec2.Code != http.StatusAccepted || !strings.Contains(rec2.Body.String(), `"deduplicated":true`) {
		t.Fatalf("expected deduplicated 202 on retry, got %d %s", rec2.Code, rec2.Body.String())
	}
}

func TestDedupReleasesOnWriteFailureAndAllowsRetry(t *testing.T) {
	tmpDir := t.TempDir()
	blocker := tmpDir + "/not-a-dir"
	c := newCollector(config{
		Token:          "secret-token-12345678",
		DataDir:        blocker,
		MaxTextChars:   200,
		PreviewChars:   50,
		MaxRequestSize: 4096,
		Location:       time.UTC,
	})
	if err := c.appendJSONLine(tmpDir, map[string]string{"seed": "1"}); err != nil {
		t.Fatalf("seed write failed: %v", err)
	}
	if err := os.WriteFile(blocker, []byte("file"), 0o600); err != nil {
		t.Fatalf("create blocker failed: %v", err)
	}

	payload := `{"event_id":"retry-me-1","content_type":"text","content":"important clipboard text"}`
	req1 := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(payload))
	req1.Header.Set("Authorization", "Bearer secret-token-12345678")
	rec1 := httptest.NewRecorder()
	c.handleEvent(rec1, req1)
	if rec1.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 when append fails, got %d", rec1.Code)
	}

	c.cfg.DataDir = tmpDir + "/events-ok"
	req2 := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(payload))
	req2.Header.Set("Authorization", "Bearer secret-token-12345678")
	rec2 := httptest.NewRecorder()
	c.handleEvent(rec2, req2)
	if rec2.Code != http.StatusAccepted || strings.Contains(rec2.Body.String(), `"deduplicated":true`) {
		t.Fatalf("retry after failed write was wrongly deduplicated or rejected: %d %s", rec2.Code, rec2.Body.String())
	}
}

func TestMultiHeaderXFFAndPruneRemovesEmptyDirs(t *testing.T) {
	req := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", nil)
	req.RemoteAddr = "127.0.0.1:50000"
	req.Header.Add("X-Forwarded-For", "198.51.100.99")
	req.Header.Add("X-Forwarded-For", "203.0.113.42")
	if got := clientIP(req); got != "203.0.113.42" {
		t.Fatalf("multi-header XFF spoof bypass: got %q, want 203.0.113.42", got)
	}

	tmpDir := t.TempDir()
	oldDir := tmpDir + "/events/2020/01"
	if err := os.MkdirAll(oldDir, 0o750); err != nil {
		t.Fatalf("mkdir failed: %v", err)
	}
	if err := os.WriteFile(oldDir+"/01.jsonl", []byte("{}\n"), 0o600); err != nil {
		t.Fatalf("write old jsonl failed: %v", err)
	}
	c := newCollector(config{
		Token:         "secret-token-12345678",
		DataDir:       tmpDir + "/events",
		RetentionDays: 7,
		Location:      time.UTC,
	})
	c.pruneOldDays(time.Date(2026, 12, 13, 12, 0, 0, 0, time.UTC))
	if _, err := os.Stat(tmpDir + "/events/2020"); !os.IsNotExist(err) {
		t.Fatalf("expected empty expired directory 2020 to be removed, stat err=%v", err)
	}
}

func TestLoadConfigRejectsPreviewExceedingMaxTextChars(t *testing.T) {
	t.Setenv("QOLLECT_TOKEN", "valid-production-token-123456")
	t.Setenv("QOLLECT_MAX_TEXT_CHARS", "300")
	t.Setenv("QOLLECT_PREVIEW_CHARS", "500")
	if _, err := loadConfig(); err == nil || !strings.Contains(err.Error(), "QOLLECT_PREVIEW_CHARS") {
		t.Fatalf("expected error when preview chars exceed max text chars, got %v", err)
	}
}

func TestHandleEventRejectsTrailingJSONGarbage(t *testing.T) {
	c := newCollector(config{
		Token:        "secret-token-12345678",
		DataDir:      t.TempDir(),
		MaxTextChars: 200,
		PreviewChars: 50,
		Location:     time.UTC,
	})
	body := `{"event_id":"e1","content_type":"text","content":"ok"}{"extra":true}`
	req := httptest.NewRequest(http.MethodPost, "/v1/clipboard-events", strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer secret-token-12345678")
	rec := httptest.NewRecorder()
	c.handleEvent(rec, req)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for trailing JSON garbage, got %d", rec.Code)
	}
}

func TestRateLimitFullTableFailsClosedAndRecoversAfterCooldown(t *testing.T) {
	c := newCollector(config{Token: "secret-token-12345678"})
	base := time.Date(2026, 12, 31, 12, 0, 0, 0, time.UTC)

	c.rateMu.Lock()
	for i := 0; i < maxTrackedRateIPs; i++ {
		c.rate[fmt.Sprintf("198.51.%d.%d", i/256, i%256)] = []time.Time{base}
	}
	c.lastRatePrune = base
	c.rateMu.Unlock()

	// Unknown IP fails closed in O(1) while table is saturated inside cooldown.
	if c.allowRequestAt("203.0.113.200", base.Add(time.Second)) {
		t.Fatal("expected unknown IP to fail closed when rate table is full")
	}
	// Existing tracked IP is still served without eviction.
	if !c.allowRequestAt("198.51.0.0", base.Add(time.Second)) {
		t.Fatal("expected already-tracked legitimate IP to remain allowed")
	}
	// Once prior entries expire and cooldown elapses, table prunes and accepts new IPs again.
	if !c.allowRequestAt("203.0.113.200", base.Add(2*time.Minute)) {
		t.Fatal("expected new IP to succeed after expired buckets are pruned")
	}
}
