package main

import (
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
	_ "time/tzdata"
	"unicode/utf8"
)

const (
	defaultPort              = "8080"
	defaultDataDir           = "/data/events"
	defaultRetentionDays     = 30
	defaultMaxTextChars      = 2000
	defaultPreviewChars      = 200
	defaultMaxRequestBytes   = 256 * 1024
	maxRatePerMinute          = 120
	maxTrackedRateIPs         = 10000
	ratePruneInterval         = 5 * time.Minute
	rateOverflowPruneCooldown = 5 * time.Second
	cleanupInterval           = time.Hour
	maxEventIDLength         = 200
	maxSourceAppRunes        = 160
	maxAITagsCount           = 32
	maxAITagRunes            = 64
	maxRecentEventIDs        = 4096
	recentEventDedupTTL      = 10 * time.Minute
	minProductionTokenLength = 16
)

type config struct {
	Token           string
	Port            string
	DataDir         string
	RetentionDays   int
	MaxTextChars    int
	PreviewChars    int
	MaxRequestSize  int64
	Location        *time.Location
	AllowShortToken bool
}

type incomingEvent struct {
	EventID     string   `json:"event_id"`
	CapturedAt  string   `json:"captured_at"`
	ContentType string   `json:"content_type"`
	Content     string   `json:"content"`
	AITags      []string `json:"ai_tags,omitempty"`
	SourceApp   string   `json:"source_app,omitempty"`
}

type storedEvent struct {
	EventID       string   `json:"event_id"`
	CapturedAt    string   `json:"captured_at"`
	ReceivedAt    string   `json:"received_at"`
	ContentType   string   `json:"content_type"`
	Content       string   `json:"content"`
	AITags        []string `json:"ai_tags,omitempty"`
	SourceApp     string   `json:"source_app,omitempty"`
	OriginalChars int      `json:"original_chars"`
	ContentSHA256 string   `json:"content_sha256"`
	Truncated     bool     `json:"truncated"`
}

type recentEventEntry struct {
	id     string
	seenAt time.Time
}

type collector struct {
	cfg           config
	mu            sync.Mutex
	rateMu        sync.Mutex
	rate          map[string][]time.Time
	lastRatePrune time.Time
	recentMu      sync.Mutex
	recentEvents  map[string]time.Time
	recentOrder   []recentEventEntry
	recentHead    int
}

func newCollector(cfg config) *collector {
	if cfg.Location == nil {
		cfg.Location = time.UTC
	}
	if cfg.MaxRequestSize <= 0 {
		cfg.MaxRequestSize = defaultMaxRequestBytes
	}
	return &collector{
		cfg:          cfg,
		rate:         make(map[string][]time.Time),
		recentEvents: make(map[string]time.Time),
	}
}

func (c *collector) location() *time.Location {
	if c.cfg.Location != nil {
		return c.cfg.Location
	}
	return time.UTC
}

func main() {
	cfg, err := loadConfig()
	if err != nil {
		log.Fatal(err)
	}

	if err := os.MkdirAll(cfg.DataDir, 0o750); err != nil {
		log.Fatalf("create data directory: %v", err)
	}

	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()

	c := newCollector(cfg)
	c.pruneOldDays(time.Now())
	go c.cleanupLoop(ctx)

	mux := http.NewServeMux()
	mux.HandleFunc("/healthz", c.handleHealth)
	mux.HandleFunc("/v1/clipboard-events", c.handleEvent)

	server := &http.Server{
		Addr:              ":" + cfg.Port,
		Handler:           loggingMiddleware(mux),
		ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout:       30 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       60 * time.Second,
	}

	errCh := make(chan error, 1)
	go func() {
		log.Printf("qollect collector listening on :%s, data=%s, retention=%dd", cfg.Port, cfg.DataDir, cfg.RetentionDays)
		errCh <- server.ListenAndServe()
	}()

	select {
	case err := <-errCh:
		if err != nil && !errors.Is(err, http.ErrServerClosed) {
			log.Fatal(err)
		}
	case <-ctx.Done():
		log.Printf("shutdown signal received, draining in-flight requests...")
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		if err := server.Shutdown(shutdownCtx); err != nil {
			log.Printf("http server shutdown error: %v", err)
		}
	}
}

func loadConfig() (config, error) {
	token := strings.TrimSpace(os.Getenv("QOLLECT_TOKEN"))
	if token == "" {
		return config{}, errors.New("QOLLECT_TOKEN is required")
	}
	if isInsecurePlaceholderToken(token) {
		return config{}, errors.New("QOLLECT_TOKEN must not use an example placeholder value")
	}
	allowShortToken := envBool("QOLLECT_ALLOW_SHORT_TOKEN", false)
	if len(token) < minProductionTokenLength {
		if !allowShortToken {
			return config{}, fmt.Errorf("QOLLECT_TOKEN must be at least %d characters long", minProductionTokenLength)
		}
		log.Printf("WARNING: QOLLECT_TOKEN is shorter than %d characters (allowed via QOLLECT_ALLOW_SHORT_TOKEN=1)", minProductionTokenLength)
	}

	retentionDays, err := envInt("QOLLECT_RETENTION_DAYS", defaultRetentionDays, 1, 3650)
	if err != nil {
		return config{}, err
	}
	maxTextChars, err := envInt("QOLLECT_MAX_TEXT_CHARS", defaultMaxTextChars, 200, 1000000)
	if err != nil {
		return config{}, err
	}
	previewChars, err := envInt("QOLLECT_PREVIEW_CHARS", defaultPreviewChars, 1, 10000)
	if err != nil {
		return config{}, err
	}
	if previewChars > maxTextChars {
		return config{}, fmt.Errorf("QOLLECT_PREVIEW_CHARS (%d) must not exceed QOLLECT_MAX_TEXT_CHARS (%d)", previewChars, maxTextChars)
	}

	locationName := strings.TrimSpace(os.Getenv("QOLLECT_TIMEZONE"))
	if locationName == "" {
		locationName = "UTC"
	}
	location, err := time.LoadLocation(locationName)
	if err != nil {
		return config{}, fmt.Errorf("load QOLLECT_TIMEZONE %q: %w", locationName, err)
	}

	port := envString("QOLLECT_PORT", defaultPort)
	if portNum, err := strconv.Atoi(port); err != nil || portNum < 1 || portNum > 65535 {
		return config{}, fmt.Errorf("invalid QOLLECT_PORT %q", port)
	}

	dataDir := filepath.Clean(envString("QOLLECT_DATA_DIR", defaultDataDir))

	return config{
		Token:           token,
		Port:            port,
		DataDir:         dataDir,
		RetentionDays:   retentionDays,
		MaxTextChars:    maxTextChars,
		PreviewChars:    previewChars,
		MaxRequestSize:  defaultMaxRequestBytes,
		Location:        location,
		AllowShortToken: allowShortToken,
	}, nil
}

func isInsecurePlaceholderToken(token string) bool {
	lower := strings.ToLower(strings.TrimSpace(token))
	switch lower {
	case "change-me", "changeme", "replace-me", "replace-with-a-long-random-token", "your-token-here":
		return true
	default:
		return false
	}
}

func envBool(name string, fallback bool) bool {
	value := strings.ToLower(strings.TrimSpace(os.Getenv(name)))
	switch value {
	case "1", "true", "yes", "on":
		return true
	case "0", "false", "no", "off":
		return false
	default:
		return fallback
	}
}

func truncateRunes(s string, maxRunes int) string {
	if maxRunes <= 0 || len(s) <= maxRunes {
		return s
	}
	runes := []rune(s)
	if len(runes) <= maxRunes {
		return s
	}
	return string(runes[:maxRunes])
}

func sanitizeLogValue(s string) string {
	r := strings.NewReplacer("\r", " ", "\n", " ", "\t", " ")
	out := strings.TrimSpace(r.Replace(s))
	if utf8.RuneCountInString(out) > 160 {
		return truncateRunes(out, 160) + "..."
	}
	return out
}

func envString(name, fallback string) string {
	if value := strings.TrimSpace(os.Getenv(name)); value != "" {
		return value
	}
	return fallback
}

func envInt(name string, fallback, minVal, maxVal int) (int, error) {
	value := strings.TrimSpace(os.Getenv(name))
	if value == "" {
		return fallback, nil
	}
	parsed, err := strconv.Atoi(value)
	if err != nil || parsed < minVal || parsed > maxVal {
		return 0, fmt.Errorf("%s must be an integer between %d and %d", name, minVal, maxVal)
	}
	return parsed, nil
}

func (c *collector) handleHealth(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	// If the caller sends an Authorization header (e.g. client "Test Connection"),
	// validate the Bearer token so misconfigured tokens fail loudly instead of silently passing.
	if strings.TrimSpace(r.Header.Get("Authorization")) != "" {
		if !c.allowRequest(clientIP(r)) {
			writeJSON(w, http.StatusTooManyRequests, map[string]string{"error": "rate limit exceeded"})
			return
		}
		if !c.authorized(r) {
			writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "unauthorized"})
			return
		}
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
}

// reserveRecentEvent checks whether eventID is already recorded within TTL.
// If not, it reserves eventID with timestamp `now` and returns (false, now).
// Callers MUST invoke releaseRecentEvent(eventID, reservedAt) if persistence fails
// so transient disk/IO errors never cause permanent silent data loss on client retry.
func (c *collector) reserveRecentEvent(eventID string, now time.Time) (bool, time.Time) {
	if eventID == "" {
		return false, time.Time{}
	}
	c.recentMu.Lock()
	defer c.recentMu.Unlock()
	if c.recentEvents == nil {
		c.recentEvents = make(map[string]time.Time)
	}
	if seenAt, ok := c.recentEvents[eventID]; ok && now.Sub(seenAt) <= recentEventDedupTTL {
		return true, seenAt
	}
	c.recentEvents[eventID] = now
	c.recentOrder = append(c.recentOrder, recentEventEntry{id: eventID, seenAt: now})

	for len(c.recentOrder)-c.recentHead > maxRecentEventIDs {
		oldest := c.recentOrder[c.recentHead]
		c.recentOrder[c.recentHead] = recentEventEntry{}
		c.recentHead++
		if currentSeenAt, ok := c.recentEvents[oldest.id]; ok && currentSeenAt.Equal(oldest.seenAt) {
			delete(c.recentEvents, oldest.id)
		}
	}
	if c.recentHead >= maxRecentEventIDs {
		remaining := len(c.recentOrder) - c.recentHead
		copy(c.recentOrder, c.recentOrder[c.recentHead:])
		for i := remaining; i < len(c.recentOrder); i++ {
			c.recentOrder[i] = recentEventEntry{}
		}
		c.recentOrder = c.recentOrder[:remaining]
		c.recentHead = 0
	}
	return false, now
}

func (c *collector) releaseRecentEvent(eventID string, reservedAt time.Time) {
	if eventID == "" {
		return
	}
	c.recentMu.Lock()
	defer c.recentMu.Unlock()
	if currentSeenAt, ok := c.recentEvents[eventID]; ok && currentSeenAt.Equal(reservedAt) {
		delete(c.recentEvents, eventID)
	}
}

func (c *collector) handleEvent(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	if !c.allowRequest(clientIP(r)) {
		writeJSON(w, http.StatusTooManyRequests, map[string]string{"error": "rate limit exceeded"})
		return
	}
	if !c.authorized(r) {
		writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "unauthorized"})
		return
	}

	r.Body = http.MaxBytesReader(w, r.Body, c.cfg.MaxRequestSize)
	defer r.Body.Close()

	var event incomingEvent
	decoder := json.NewDecoder(r.Body)
	if err := decoder.Decode(&event); err != nil {
		var maxBytesErr *http.MaxBytesError
		if errors.As(err, &maxBytesErr) {
			writeJSON(w, http.StatusRequestEntityTooLarge, map[string]string{"error": "payload too large"})
			return
		}
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid JSON"})
		return
	}
	if err := decoder.Decode(&struct{}{}); !errors.Is(err, io.EOF) {
		var maxBytesErr *http.MaxBytesError
		if errors.As(err, &maxBytesErr) {
			writeJSON(w, http.StatusRequestEntityTooLarge, map[string]string{"error": "payload too large"})
			return
		}
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid JSON"})
		return
	}

	stored, err := c.normalize(event)
	if err != nil {
		status := http.StatusBadRequest
		if strings.Contains(err.Error(), "content type") {
			status = http.StatusUnsupportedMediaType
		}
		writeJSON(w, status, map[string]string{"error": err.Error()})
		return
	}

	hasClientEventID := strings.TrimSpace(event.EventID) != ""
	var reservedAt time.Time
	if hasClientEventID {
		var dup bool
		dup, reservedAt = c.reserveRecentEvent(stored.EventID, time.Now())
		if dup {
			writeJSON(w, http.StatusAccepted, map[string]interface{}{
				"accepted":     true,
				"deduplicated": true,
				"event_id":     stored.EventID,
				"truncated":    stored.Truncated,
			})
			return
		}
	}

	if err := c.append(stored); err != nil {
		if hasClientEventID {
			c.releaseRecentEvent(stored.EventID, reservedAt)
		}
		log.Printf("append event failed: %v", err)
		writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "store failed"})
		return
	}

	writeJSON(w, http.StatusAccepted, map[string]interface{}{
		"accepted":  true,
		"event_id":  stored.EventID,
		"truncated": stored.Truncated,
	})
}

func isTrustedProxyIP(host string) bool {
	ip := net.ParseIP(strings.TrimSpace(host))
	if ip == nil {
		return false
	}
	return ip.IsLoopback() || ip.IsPrivate()
}

func clientIP(r *http.Request) string {
	remoteHost := r.RemoteAddr
	if host, _, err := net.SplitHostPort(r.RemoteAddr); err == nil {
		remoteHost = host
	}
	remoteHost = strings.TrimSpace(remoteHost)

	// Only trust forwarding headers when the direct peer is a local/private reverse proxy
	// (e.g., Caddy/Nginx on 127.0.0.1 or Docker bridge); ignore spoofed headers from public peers.
	if isTrustedProxyIP(remoteHost) {
		xffHeaders := r.Header.Values("X-Forwarded-For")
		if len(xffHeaders) > 0 {
			var parts []string
			for _, hdr := range xffHeaders {
				for _, p := range strings.Split(hdr, ",") {
					if trimmed := strings.TrimSpace(p); trimmed != "" {
						parts = append(parts, trimmed)
					}
				}
			}
			for i := len(parts) - 1; i >= 0; i-- {
				candidate := parts[i]
				if parsed := net.ParseIP(candidate); parsed != nil {
					if !isTrustedProxyIP(candidate) || i == 0 {
						return parsed.String()
					}
				}
			}
		}
		if xri := strings.TrimSpace(r.Header.Get("X-Real-IP")); xri != "" {
			if parsed := net.ParseIP(xri); parsed != nil {
				return parsed.String()
			}
		}
	}

	return remoteHost
}

func (c *collector) pruneRateMapLocked(cutoff time.Time) {
	for key, entries := range c.rate {
		kept := entries[:0]
		for _, entry := range entries {
			if entry.After(cutoff) {
				kept = append(kept, entry)
			}
		}
		if len(kept) == 0 {
			delete(c.rate, key)
		} else {
			c.rate[key] = kept
		}
	}
}

func (c *collector) pruneRateTable(now time.Time) {
	cutoff := now.Add(-time.Minute)
	c.rateMu.Lock()
	defer c.rateMu.Unlock()
	c.pruneRateMapLocked(cutoff)
	c.lastRatePrune = now
}

func (c *collector) allowRequest(ip string) bool {
	return c.allowRequestAt(ip, time.Now())
}

func (c *collector) allowRequestAt(ip string, now time.Time) bool {
	cutoff := now.Add(-time.Minute)
	c.rateMu.Lock()
	defer c.rateMu.Unlock()

	if c.rate == nil {
		c.rate = make(map[string][]time.Time)
	}
	if len(c.rate) > 1024 && now.Sub(c.lastRatePrune) >= ratePruneInterval {
		c.pruneRateMapLocked(cutoff)
		c.lastRatePrune = now
	}

	entries, exists := c.rate[ip]
	if !exists && len(c.rate) >= maxTrackedRateIPs {
		if now.Sub(c.lastRatePrune) >= rateOverflowPruneCooldown {
			c.pruneRateMapLocked(cutoff)
			c.lastRatePrune = now
		}
		if len(c.rate) >= maxTrackedRateIPs {
			return false
		}
	}

	kept := entries[:0]
	for _, entry := range entries {
		if entry.After(cutoff) {
			kept = append(kept, entry)
		}
	}
	if len(kept) >= maxRatePerMinute {
		c.rate[ip] = kept
		return false
	}
	c.rate[ip] = append(kept, now)
	return true
}

func (c *collector) authorized(r *http.Request) bool {
	const prefix = "Bearer "
	value := r.Header.Get("Authorization")
	if !strings.HasPrefix(value, prefix) {
		return false
	}
	provided := strings.TrimSpace(strings.TrimPrefix(value, prefix))
	if provided == "" || c.cfg.Token == "" {
		return false
	}
	providedDigest := sha256.Sum256([]byte(provided))
	expectedDigest := sha256.Sum256([]byte(c.cfg.Token))
	return subtle.ConstantTimeCompare(providedDigest[:], expectedDigest[:]) == 1
}

func (c *collector) normalize(event incomingEvent) (storedEvent, error) {
	contentType := strings.ToLower(strings.TrimSpace(event.ContentType))
	if !isTextContentType(contentType) {
		return storedEvent{}, fmt.Errorf("unsupported content type %q", event.ContentType)
	}
	if event.Content == "" {
		return storedEvent{}, errors.New("content is required")
	}
	if !utf8.ValidString(event.Content) {
		return storedEvent{}, errors.New("content must be valid UTF-8")
	}

	eventID := strings.TrimSpace(event.EventID)
	if len(eventID) > maxEventIDLength {
		return storedEvent{}, fmt.Errorf("event_id is too long")
	}
	if eventID == "" {
		eventID = fmt.Sprintf("%d", time.Now().UnixNano())
	}

	originalChars := utf8.RuneCountInString(event.Content)
	digest := sha256.Sum256([]byte(event.Content))
	content := event.Content
	truncated := originalChars > c.cfg.MaxTextChars
	if truncated {
		content = string([]rune(event.Content)[:min(c.cfg.PreviewChars, originalChars)])
	}

	capturedAt := strings.TrimSpace(event.CapturedAt)
	if capturedAt == "" {
		capturedAt = time.Now().UTC().Format(time.RFC3339Nano)
	} else if _, err := time.Parse(time.RFC3339Nano, capturedAt); err != nil {
		capturedAt = time.Now().UTC().Format(time.RFC3339Nano)
	}

	return storedEvent{
		EventID:       eventID,
		CapturedAt:    capturedAt,
		ReceivedAt:    time.Now().UTC().Format(time.RFC3339Nano),
		ContentType:   contentType,
		Content:       content,
		AITags:        normalizeAITags(event.AITags),
		SourceApp:     truncateRunes(strings.TrimSpace(event.SourceApp), maxSourceAppRunes),
		OriginalChars: originalChars,
		ContentSHA256: hex.EncodeToString(digest[:]),
		Truncated:     truncated,
	}, nil
}

func normalizeAITags(tags []string) []string {
	result := make([]string, 0, min(len(tags), maxAITagsCount))
	for _, tag := range tags {
		if len(result) >= maxAITagsCount {
			break
		}
		if normalized := truncateRunes(strings.TrimSpace(tag), maxAITagRunes); normalized != "" {
			result = append(result, normalized)
		}
	}
	return result
}

func isTextContentType(contentType string) bool {
	if contentType == "" || contentType == "text" || contentType == "text/plain" || contentType == "text/uri-list" || contentType == "link" || contentType == "url" || contentType == "markdown" || contentType == "code" {
		return true
	}
	return strings.HasPrefix(contentType, "text/")
}

func (c *collector) appendJSONLine(baseDir string, payload interface{}) error {
	line, err := json.Marshal(payload)
	if err != nil {
		return err
	}
	line = append(line, '\n')

	day := time.Now().In(c.location()).Format("2006/01/02")
	path := filepath.Join(baseDir, day+".jsonl")

	c.mu.Lock()
	defer c.mu.Unlock()

	if err := os.MkdirAll(filepath.Dir(path), 0o750); err != nil {
		return err
	}
	file, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		return err
	}

	var origSize int64 = -1
	if info, statErr := file.Stat(); statErr == nil {
		origSize = info.Size()
	}

	if _, writeErr := file.Write(line); writeErr != nil {
		if origSize >= 0 {
			_ = file.Truncate(origSize)
		}
		_ = file.Close()
		return writeErr
	}
	if closeErr := file.Close(); closeErr != nil {
		return closeErr
	}
	return nil
}

func (c *collector) append(event storedEvent) error {
	return c.appendJSONLine(c.cfg.DataDir, event)
}

func (c *collector) cleanupLoop(ctx context.Context) {
	ticker := time.NewTicker(cleanupInterval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case now := <-ticker.C:
			c.pruneOldDays(now)
			c.pruneRateTable(now)
		}
	}
}

func (c *collector) pruneOldDays(now time.Time) {
	loc := c.location()
	nowLoc := now.In(loc)
	startOfToday := time.Date(nowLoc.Year(), nowLoc.Month(), nowLoc.Day(), 0, 0, 0, 0, loc)
	cutoff := startOfToday.AddDate(0, 0, -c.cfg.RetentionDays)

	baseDir := c.cfg.DataDir
	if strings.TrimSpace(baseDir) == "" {
		return
	}
	var subdirs []string
	_ = filepath.Walk(baseDir, func(path string, info os.FileInfo, walkErr error) error {
		if walkErr != nil {
			log.Printf("prune walk skipped %s: %v", path, walkErr)
			return nil
		}
		if info == nil {
			return nil
		}
		if info.IsDir() {
			if path != baseDir {
				subdirs = append(subdirs, path)
			}
			return nil
		}
		if filepath.Ext(path) != ".jsonl" {
			return nil
		}
		relative, err := filepath.Rel(baseDir, path)
		if err != nil {
			return nil
		}
		datePath := strings.TrimSuffix(filepath.ToSlash(relative), ".jsonl")
		date, err := time.ParseInLocation("2006/01/02", datePath, loc)
		if err == nil && date.Before(cutoff) {
			c.mu.Lock()
			removeErr := os.Remove(path)
			c.mu.Unlock()
			if removeErr != nil && !errors.Is(removeErr, os.ErrNotExist) {
				log.Printf("remove expired file %s: %v", path, removeErr)
			}
		}
		return nil
	})

	// Remove now-empty YYYY/MM and YYYY directories deepest-first.
	sort.Slice(subdirs, func(i, j int) bool {
		return len(subdirs[i]) > len(subdirs[j])
	})
	for _, dir := range subdirs {
		c.mu.Lock()
		_ = os.Remove(dir)
		c.mu.Unlock()
	}
}

func writeJSON(w http.ResponseWriter, status int, value interface{}) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(value)
}

type statusCaptureWriter struct {
	http.ResponseWriter
	status int
}

func (w *statusCaptureWriter) WriteHeader(code int) {
	w.status = code
	w.ResponseWriter.WriteHeader(code)
}

func loggingMiddleware(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		started := time.Now()
		sw := &statusCaptureWriter{ResponseWriter: w, status: http.StatusOK}
		next.ServeHTTP(sw, r)
		// Avoid filling container logs on unauthenticated healthy Docker healthchecks.
		if r.URL.Path == "/healthz" && r.Method == http.MethodGet && sw.status == http.StatusOK && strings.TrimSpace(r.Header.Get("Authorization")) == "" {
			return
		}
		log.Printf("%s %s %d (%s)", r.Method, sanitizeLogValue(r.URL.Path), sw.status, time.Since(started).Round(time.Millisecond))
	})
}
