package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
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
	defaultContextDir        = "/data/context"
	defaultRetentionDays     = 30
	defaultMaxTextChars      = 2000
	defaultPreviewChars      = 200
	defaultMaxRequestBytes   = 256 * 1024
	defaultMaxSnapshotBytes  = 4 * 1024 * 1024
	maxVisionResponseBytes   = 2 * 1024 * 1024
	maxVisionErrorBodyBytes  = 64 * 1024
	maxStoredRawErrorRunes   = 4096
	maxRatePerMinute         = 120
	maxTrackedRateIPs        = 10000
	ratePruneInterval        = 5 * time.Minute
	maxConcurrentSnapshots   = 32
	cleanupInterval          = time.Hour
	maxEventIDLength         = 200
	maxSourceAppRunes        = 160
	maxWindowTitleRunes      = 320
	maxAITagsCount           = 32
	maxAITagRunes            = 64
	maxSnapshotMessages      = 500
	maxRecentEventIDs        = 4096
	recentEventDedupTTL      = 10 * time.Minute
	maxRecentImageHashes     = 4096
	defaultVisionDedupTTLSec = 3600
	defaultAlert402Threshold = 3
	defaultAlertCooldownSec  = 6 * 3600
	minProductionTokenLength = 16
)

var (
	_, cgnatCIDR, _   = net.ParseCIDR("100.64.0.0/10")
	_, awsIMDSv6, _   = net.ParseCIDR("fd00:ec2::/32")
	_, ipv4Mapped, _  = net.ParseCIDR("::ffff:0:0/96")
	_, ipv4Compat, _  = net.ParseCIDR("::/96")
	_, nat64Prefix, _ = net.ParseCIDR("64:ff9b::/96")
)

type config struct {
	Token          string
	Port           string
	DataDir        string
	ContextDir     string
	RetentionDays  int
	MaxTextChars   int
	PreviewChars   int
	MaxRequestSize int64
	Location       *time.Location
	AIAPIKey          string
	AIBaseURL         string
	AIModel           string
	SelfIdentity      string
	AllowShortToken   bool
	VisionDenyApps    []string
	VisionDedupTTL    time.Duration
	AlertWebhookURL   string
	Alert402Threshold int
	AlertCooldown     time.Duration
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

type contextSnapshotRequest struct {
	CapturedAt  string                  `json:"captured_at"`
	SourceApp   string                  `json:"source_app"`
	WindowTitle string                  `json:"window_title"`
	ImageFormat string                  `json:"image_format,omitempty"`
	ImageBase64 string                  `json:"image_base64,omitempty"`
	Engine      string                  `json:"engine,omitempty"`
	Messages    []storedDialogueMessage `json:"messages,omitempty"`
}

type storedDialogueMessage struct {
	Speaker string `json:"speaker"`
	Role    string `json:"role"`
	Time    string `json:"time,omitempty"`
	Content string `json:"content"`
}

type storedContextSnapshot struct {
	CapturedAt  string                  `json:"captured_at"`
	ReceivedAt  string                  `json:"received_at"`
	SourceApp   string                  `json:"source_app"`
	WindowTitle string                  `json:"window_title"`
	Model       string                  `json:"model,omitempty"`
	RawResponse string                  `json:"raw_response,omitempty"`
	Messages    []storedDialogueMessage `json:"messages,omitempty"`
	Error       string                  `json:"error,omitempty"`
}

type openAIMessageContent struct {
	Type     string          `json:"type"`
	Text     string          `json:"text,omitempty"`
	ImageURL *openAIImageURL `json:"image_url,omitempty"`
}

type openAIImageURL struct {
	URL string `json:"url"`
}

type openAIChatMessage struct {
	Role    string                 `json:"role"`
	Content []openAIMessageContent `json:"content"`
}

type openAIChatRequest struct {
	Model       string              `json:"model"`
	Temperature *float64            `json:"temperature,omitempty"`
	Messages    []openAIChatMessage `json:"messages"`
}

type openAIChatResponse struct {
	Choices []struct {
		Message struct {
			Content string `json:"content"`
		} `json:"message"`
	} `json:"choices"`
	Error *struct {
		Message string `json:"message"`
	} `json:"error,omitempty"`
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
	recentMu        sync.Mutex
	recentEvents    map[string]time.Time
	recentOrder     []recentEventEntry
	recentHead      int
	imageMu         sync.Mutex
	recentImages    map[string]time.Time
	imageOrder      []recentEventEntry
	imageHead       int
	alertMu         sync.Mutex
	consecutive402  int
	in402Outage     bool
	last402AlertAt  time.Time
	visionClient    *http.Client
	visionSem       chan struct{}
	snapshotSem     chan struct{}
	bgMu            sync.Mutex
	shuttingDown    bool
	bgWG            sync.WaitGroup
	baseCtx         context.Context
	baseCancel      context.CancelFunc
}

func isBlockedUpstreamIP(ip net.IP) bool {
	if ip == nil {
		return true
	}
	if ip4 := ip.To4(); ip4 != nil {
		ip = ip4
	}
	if ip.IsLoopback() {
		return false
	}
	if ip.IsUnspecified() || ip.IsLinkLocalUnicast() || ip.IsLinkLocalMulticast() || ip.IsMulticast() || ip.IsInterfaceLocalMulticast() {
		return true
	}
	if cgnatCIDR != nil && cgnatCIDR.Contains(ip) {
		return true
	}
	if awsIMDSv6 != nil && awsIMDSv6.Contains(ip) {
		return true
	}
	if ipv4Compat != nil && ip.To4() == nil && ipv4Compat.Contains(ip) {
		return true
	}
	if nat64Prefix != nil && ip.To4() == nil && nat64Prefix.Contains(ip) {
		embedded := net.IP(ip[12:16])
		return isBlockedUpstreamIP(embedded)
	}
	if ipv4Mapped != nil && ip.To4() == nil && ipv4Mapped.Contains(ip) {
		embedded := net.IP(ip[12:16])
		return isBlockedUpstreamIP(embedded)
	}
	return false
}

func newVisionHTTPClient() *http.Client {
	dialer := &net.Dialer{
		Timeout:   15 * time.Second,
		KeepAlive: 30 * time.Second,
	}
	transport := &http.Transport{
		Proxy: nil,
		DialContext: func(ctx context.Context, network, addr string) (net.Conn, error) {
			host, port, err := net.SplitHostPort(addr)
			if err != nil {
				return nil, err
			}
			ips, err := net.DefaultResolver.LookupIPAddr(ctx, host)
			if err != nil {
				return nil, err
			}
			if len(ips) == 0 {
				return nil, errors.New("DNS resolution returned no addresses")
			}
			var allowed []net.IP
			for _, ipAddr := range ips {
				if isBlockedUpstreamIP(ipAddr.IP) {
					return nil, fmt.Errorf("upstream address %s is blocked", ipAddr.IP.String())
				}
				allowed = append(allowed, ipAddr.IP)
			}
			var lastErr error
			for _, ip := range allowed {
				conn, dialErr := dialer.DialContext(ctx, network, net.JoinHostPort(ip.String(), port))
				if dialErr == nil {
					return conn, nil
				}
				lastErr = dialErr
			}
			if lastErr != nil {
				return nil, lastErr
			}
			return nil, errors.New("failed to connect to upstream AI host")
		},
		TLSHandshakeTimeout:   15 * time.Second,
		ResponseHeaderTimeout: 90 * time.Second,
		IdleConnTimeout:       60 * time.Second,
		MaxIdleConns:          16,
		MaxIdleConnsPerHost:   4,
	}
	return &http.Client{
		Timeout:   120 * time.Second,
		Transport: transport,
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
}

func newCollector(cfg config) *collector {
	if cfg.Location == nil {
		cfg.Location = time.UTC
	}
	baseCtx, baseCancel := context.WithCancel(context.Background())
	return &collector{
		cfg:          cfg,
		rate:         make(map[string][]time.Time),
		recentEvents: make(map[string]time.Time),
		recentImages: make(map[string]time.Time),
		visionClient: newVisionHTTPClient(),
		visionSem:    make(chan struct{}, 2),
		snapshotSem:  make(chan struct{}, maxConcurrentSnapshots),
		baseCtx:      baseCtx,
		baseCancel:   baseCancel,
	}
}

func (c *collector) location() *time.Location {
	if c.cfg.Location != nil {
		return c.cfg.Location
	}
	return time.UTC
}

func (c *collector) runtimeContext() context.Context {
	if c.baseCtx != nil {
		return c.baseCtx
	}
	return context.Background()
}

func (c *collector) beginBackgroundTask() bool {
	c.bgMu.Lock()
	defer c.bgMu.Unlock()
	if c.shuttingDown {
		return false
	}
	c.bgWG.Add(1)
	return true
}

func (c *collector) stopAcceptingBackgroundTasks() {
	c.bgMu.Lock()
	c.shuttingDown = true
	c.bgMu.Unlock()
	if c.baseCancel != nil {
		c.baseCancel()
	}
}

func main() {
	cfg, err := loadConfig()
	if err != nil {
		log.Fatal(err)
	}

	if err := os.MkdirAll(cfg.DataDir, 0o750); err != nil {
		log.Fatalf("create data directory: %v", err)
	}
	if err := os.MkdirAll(cfg.ContextDir, 0o750); err != nil {
		log.Fatalf("create context directory: %v", err)
	}

	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()

	c := newCollector(cfg)
	c.pruneOldDays(time.Now())
	go c.cleanupLoop(ctx)

	mux := http.NewServeMux()
	mux.HandleFunc("/healthz", c.handleHealth)
	mux.HandleFunc("/v1/clipboard-events", c.handleEvent)
	mux.HandleFunc("/v1/context-snapshots", c.handleContextSnapshot)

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
		log.Printf("qollect collector listening on :%s, data=%s, context=%s, retention=%dd", cfg.Port, cfg.DataDir, cfg.ContextDir, cfg.RetentionDays)
		errCh <- server.ListenAndServe()
	}()

	select {
	case err := <-errCh:
		if err != nil && !errors.Is(err, http.ErrServerClosed) {
			log.Fatal(err)
		}
	case <-ctx.Done():
		log.Printf("shutdown signal received, draining in-flight requests...")
		c.stopAcceptingBackgroundTasks()
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		if err := server.Shutdown(shutdownCtx); err != nil {
			log.Printf("http server shutdown error: %v", err)
		}
		done := make(chan struct{})
		go func() {
			c.bgWG.Wait()
			close(done)
		}()
		select {
		case <-done:
			log.Printf("all background snapshot workers drained cleanly")
		case <-time.After(15 * time.Second):
			log.Printf("timed out waiting for background snapshot workers")
		}
		if c.visionClient != nil {
			c.visionClient.CloseIdleConnections()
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

	locationName := strings.TrimSpace(os.Getenv("QOLLECT_TIMEZONE"))
	if locationName == "" {
		locationName = "UTC"
	}
	location, err := time.LoadLocation(locationName)
	if err != nil {
		return config{}, fmt.Errorf("load QOLLECT_TIMEZONE %q: %w", locationName, err)
	}

	aiAPIKey := strings.TrimSpace(os.Getenv("QOLLECT_AI_API_KEY"))
	aiBaseURL := envString("QOLLECT_AI_BASE_URL", "https://api.siliconflow.cn/v1")
	if err := validateAIBaseURL(aiBaseURL); err != nil {
		return config{}, fmt.Errorf("invalid QOLLECT_AI_BASE_URL: %w", err)
	}
	aiModel := envString("QOLLECT_AI_MODEL", "Qwen/Qwen3-VL-32B-Instruct")
	selfIdentity := strings.TrimSpace(os.Getenv("QOLLECT_SELF_IDENTITY"))
	visionDenyApps := parseCommaList(os.Getenv("QOLLECT_VISION_DENY_APPS"))
	visionDedupSec, err := envInt("QOLLECT_VISION_DEDUP_TTL_SEC", defaultVisionDedupTTLSec, 0, 7*86400)
	if err != nil {
		return config{}, err
	}
	alertWebhookURL := strings.TrimSpace(os.Getenv("QOLLECT_ALERT_WEBHOOK_URL"))
	if alertWebhookURL != "" {
		if err := validateWebhookURL(alertWebhookURL); err != nil {
			return config{}, fmt.Errorf("invalid QOLLECT_ALERT_WEBHOOK_URL: %w", err)
		}
	}
	alert402Threshold, err := envInt("QOLLECT_ALERT_402_THRESHOLD", defaultAlert402Threshold, 1, 100)
	if err != nil {
		return config{}, err
	}
	alertCooldownSec, err := envInt("QOLLECT_ALERT_COOLDOWN_SEC", defaultAlertCooldownSec, 60, 7*86400)
	if err != nil {
		return config{}, err
	}

	port := envString("QOLLECT_PORT", defaultPort)
	if portNum, err := strconv.Atoi(port); err != nil || portNum < 1 || portNum > 65535 {
		return config{}, fmt.Errorf("invalid QOLLECT_PORT %q", port)
	}

	dataDir := filepath.Clean(envString("QOLLECT_DATA_DIR", defaultDataDir))
	contextDir := filepath.Clean(envString("QOLLECT_CONTEXT_DIR", defaultContextDir))
	if dataDir == contextDir {
		return config{}, errors.New("QOLLECT_DATA_DIR and QOLLECT_CONTEXT_DIR must be distinct directories")
	}

	return config{
		Token:             token,
		Port:              port,
		DataDir:           dataDir,
		ContextDir:        contextDir,
		RetentionDays:     retentionDays,
		MaxTextChars:      maxTextChars,
		PreviewChars:      previewChars,
		MaxRequestSize:    defaultMaxRequestBytes,
		Location:          location,
		AIAPIKey:          aiAPIKey,
		AIBaseURL:         aiBaseURL,
		AIModel:           aiModel,
		SelfIdentity:      selfIdentity,
		AllowShortToken:   allowShortToken,
		VisionDenyApps:    visionDenyApps,
		VisionDedupTTL:    time.Duration(visionDedupSec) * time.Second,
		AlertWebhookURL:   alertWebhookURL,
		Alert402Threshold: alert402Threshold,
		AlertCooldown:     time.Duration(alertCooldownSec) * time.Second,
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

func validateAIBaseURL(raw string) error {
	parsed, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || parsed.Host == "" {
		return errors.New("must be a valid URL with host")
	}
	if parsed.User != nil {
		return errors.New("AI base URL must not contain credentials")
	}
	if parsed.RawQuery != "" || parsed.Fragment != "" {
		return errors.New("AI base URL must not contain query or fragment")
	}
	host := strings.ToLower(strings.TrimSuffix(parsed.Hostname(), "."))
	if host == "metadata.google.internal" || host == "metadata.goog" || host == "metadata.azure.internal" || host == "metadata" || host == "instance-data" {
		return errors.New("cloud metadata host is blocked")
	}
	isLoopback := host == "localhost" || strings.HasSuffix(host, ".localhost")
	if ip := net.ParseIP(host); ip != nil {
		if isBlockedUpstreamIP(ip) {
			return errors.New("blocked internal/metadata IP address")
		}
		isLoopback = ip.IsLoopback()
	}
	switch parsed.Scheme {
	case "https":
		return nil
	case "http":
		if isLoopback {
			return nil
		}
		return errors.New("remote AI base URL must use https://")
	default:
		return fmt.Errorf("unsupported scheme %q", parsed.Scheme)
	}
}

func validateWebhookURL(raw string) error {
	parsed, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || parsed.Host == "" {
		return errors.New("must be a valid URL with host")
	}
	if parsed.User != nil {
		return errors.New("webhook URL must not contain credentials")
	}
	if parsed.Fragment != "" {
		return errors.New("webhook URL must not contain fragment")
	}
	host := strings.ToLower(strings.TrimSuffix(parsed.Hostname(), "."))
	if host == "metadata.google.internal" || host == "metadata.goog" || host == "metadata.azure.internal" || host == "metadata" || host == "instance-data" {
		return errors.New("cloud metadata host is blocked")
	}
	isLoopback := host == "localhost" || strings.HasSuffix(host, ".localhost")
	if ip := net.ParseIP(host); ip != nil {
		if isBlockedUpstreamIP(ip) {
			return errors.New("blocked internal/metadata IP address")
		}
		isLoopback = ip.IsLoopback()
	}
	switch parsed.Scheme {
	case "https":
		return nil
	case "http":
		if isLoopback {
			return nil
		}
		return errors.New("remote webhook URL must use https://")
	default:
		return fmt.Errorf("unsupported scheme %q", parsed.Scheme)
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

func parseCommaList(raw string) []string {
	var out []string
	for _, part := range strings.Split(raw, ",") {
		if trimmed := strings.ToLower(strings.TrimSpace(part)); trimmed != "" {
			out = append(out, trimmed)
		}
	}
	return out
}

func isDeniedVisionApp(sourceApp string, denyList []string) bool {
	if len(denyList) == 0 {
		return false
	}
	app := strings.ToLower(strings.TrimSpace(sourceApp))
	if app == "" {
		return false
	}
	isWorkWeChat := strings.Contains(app, "企业微信") || strings.Contains(app, "wxwork") || strings.Contains(app, "wecom")
	for _, entry := range denyList {
		if (entry == "微信" || entry == "weixin" || entry == "wechat") && isWorkWeChat {
			continue
		}
		if strings.Contains(app, entry) {
			return true
		}
	}
	return false
}

func isBalanceOrQuotaError(statusCode int, errBody string) bool {
	if statusCode == http.StatusPaymentRequired {
		return true
	}
	lower := strings.ToLower(errBody)
	return strings.Contains(lower, `"code":30001`) || strings.Contains(lower, "balance is insufficient")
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

	// Evict stale or excess entries without copying the whole queue on every request.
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

func validateBase64Payload(raw string) (string, [32]byte, error) {
	cleaned := strings.Map(func(r rune) rune {
		if r == ' ' || r == '\t' || r == '\r' || r == '\n' {
			return -1
		}
		return r
	}, raw)
	if cleaned == "" {
		return "", [32]byte{}, errors.New("image_base64 is empty")
	}
	decoded, err := base64.StdEncoding.DecodeString(cleaned)
	if err != nil {
		return "", [32]byte{}, errors.New("image_base64 is not valid base64")
	}
	return cleaned, sha256.Sum256(decoded), nil
}

func (c *collector) reserveRecentImage(imageHash string, now time.Time) (bool, time.Time) {
	if imageHash == "" || c.cfg.VisionDedupTTL <= 0 {
		return false, time.Time{}
	}
	c.imageMu.Lock()
	defer c.imageMu.Unlock()
	if c.recentImages == nil {
		c.recentImages = make(map[string]time.Time)
	}
	if seenAt, ok := c.recentImages[imageHash]; ok && now.Sub(seenAt) <= c.cfg.VisionDedupTTL {
		return true, seenAt
	}
	c.recentImages[imageHash] = now
	c.imageOrder = append(c.imageOrder, recentEventEntry{id: imageHash, seenAt: now})

	for len(c.imageOrder)-c.imageHead > maxRecentImageHashes {
		oldest := c.imageOrder[c.imageHead]
		c.imageOrder[c.imageHead] = recentEventEntry{}
		c.imageHead++
		if currentSeenAt, ok := c.recentImages[oldest.id]; ok && currentSeenAt.Equal(oldest.seenAt) {
			delete(c.recentImages, oldest.id)
		}
	}
	if c.imageHead >= maxRecentImageHashes {
		remaining := len(c.imageOrder) - c.imageHead
		copy(c.imageOrder, c.imageOrder[c.imageHead:])
		for i := remaining; i < len(c.imageOrder); i++ {
			c.imageOrder[i] = recentEventEntry{}
		}
		c.imageOrder = c.imageOrder[:remaining]
		c.imageHead = 0
	}
	return false, now
}

func (c *collector) releaseRecentImage(imageHash string, reservedAt time.Time) {
	if imageHash == "" {
		return
	}
	c.imageMu.Lock()
	defer c.imageMu.Unlock()
	if currentSeenAt, ok := c.recentImages[imageHash]; ok && currentSeenAt.Equal(reservedAt) {
		delete(c.recentImages, imageHash)
	}
}

func (c *collector) recordVisionResult(statusCode int, errBody string, callErr error) {
	now := time.Now()
	threshold := c.cfg.Alert402Threshold
	if threshold <= 0 {
		threshold = defaultAlert402Threshold
	}
	cooldown := c.cfg.AlertCooldown
	if cooldown <= 0 {
		cooldown = defaultAlertCooldownSec * time.Second
	}

	if callErr == nil {
		var sendRecovery bool
		c.alertMu.Lock()
		if c.in402Outage {
			sendRecovery = true
		}
		c.consecutive402 = 0
		c.in402Outage = false
		c.last402AlertAt = time.Time{}
		c.alertMu.Unlock()
		if sendRecovery {
			msg := fmt.Sprintf("✅ **[qollect-collector] Vision AI 已恢复**\n- 模型：`%s`\n- 时间：`%s`\n- 状态：上游推理已重新返回 HTTP 200", c.cfg.AIModel, now.In(c.location()).Format("2006-01-02 15:04:05"))
			log.Printf("[RECOVERED] Vision AI recovered for model %s", sanitizeLogValue(c.cfg.AIModel))
			c.sendAlertAsync(msg)
		}
		return
	}

	if !isBalanceOrQuotaError(statusCode, errBody) {
		return
	}

	var shouldAlert bool
	var count int
	c.alertMu.Lock()
	c.consecutive402++
	count = c.consecutive402
	if count >= threshold && (!c.in402Outage || now.Sub(c.last402AlertAt) >= cooldown) {
		c.in402Outage = true
		c.last402AlertAt = now
		shouldAlert = true
	}
	c.alertMu.Unlock()

	if shouldAlert {
		msg := fmt.Sprintf("🚨 **[qollect-collector] Vision AI 连续 %d 次余额/配额不足 (HTTP %d)**\n- 模型：`%s`\n- 时间：`%s`\n- 详情：`%s`\n- 处置：请检查上游账户余额或更换 `QOLLECT_AI_API_KEY`", count, statusCode, c.cfg.AIModel, now.In(c.location()).Format("2006-01-02 15:04:05"), truncateRunes(sanitizeLogValue(errBody), 200))
		log.Printf("[ALERT] Vision AI hit %d consecutive balance/quota failures (status=%d, model=%s)", count, statusCode, sanitizeLogValue(c.cfg.AIModel))
		c.sendAlertAsync(msg)
	}
}

func (c *collector) sendAlertAsync(markdownContent string) {
	webhookURL := strings.TrimSpace(c.cfg.AlertWebhookURL)
	if webhookURL == "" {
		return
	}
	payloadBytes, err := json.Marshal(map[string]interface{}{
		"msgtype": "markdown",
		"markdown": map[string]string{
			"content": markdownContent,
		},
	})
	if err != nil {
		log.Printf("alert marshal error: %v", err)
		return
	}
	client := c.visionClient
	if client == nil {
		client = newVisionHTTPClient()
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		req, reqErr := http.NewRequestWithContext(ctx, http.MethodPost, webhookURL, bytes.NewReader(payloadBytes))
		if reqErr != nil {
			log.Printf("alert request build error: %v", reqErr)
			return
		}
		req.Header.Set("Content-Type", "application/json")
		resp, doErr := client.Do(req)
		if doErr != nil {
			log.Printf("alert webhook send error: %v", doErr)
			return
		}
		defer resp.Body.Close()
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
		if resp.StatusCode < 200 || resp.StatusCode >= 300 {
			log.Printf("alert webhook returned HTTP %d", resp.StatusCode)
			return
		}
		log.Printf("alert webhook sent (HTTP %d)", resp.StatusCode)
	}()
}

func (c *collector) handleContextSnapshot(w http.ResponseWriter, r *http.Request) {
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

	r.Body = http.MaxBytesReader(w, r.Body, defaultMaxSnapshotBytes)
	defer r.Body.Close()

	var req contextSnapshotRequest
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		var maxBytesErr *http.MaxBytesError
		if errors.As(err, &maxBytesErr) {
			writeJSON(w, http.StatusRequestEntityTooLarge, map[string]string{"error": "snapshot payload too large"})
			return
		}
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid JSON"})
		return
	}

	req.SourceApp = truncateRunes(strings.TrimSpace(req.SourceApp), maxSourceAppRunes)
	req.WindowTitle = truncateRunes(strings.TrimSpace(req.WindowTitle), maxWindowTitleRunes)
	if strings.TrimSpace(req.CapturedAt) == "" {
		req.CapturedAt = time.Now().UTC().Format(time.RFC3339Nano)
	}

	if len(req.Messages) == 0 && strings.TrimSpace(req.ImageBase64) == "" {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "either messages or image_base64 is required"})
		return
	}

	if len(req.Messages) > 0 {
		if len(req.Messages) > maxSnapshotMessages {
			req.Messages = req.Messages[:maxSnapshotMessages]
		}
		modelName := strings.TrimSpace(req.Engine)
		if modelName == "" {
			modelName = "local_ocr"
		}
		record := storedContextSnapshot{
			CapturedAt:  req.CapturedAt,
			ReceivedAt:  time.Now().UTC().Format(time.RFC3339Nano),
			SourceApp:   req.SourceApp,
			WindowTitle: req.WindowTitle,
			Model:       modelName,
			Messages:    req.Messages,
		}
		log.Printf("Received %d local OCR messages for %s (%s)", len(req.Messages), sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
		if appendErr := c.appendContext(record); appendErr != nil {
			log.Printf("Failed to append context snapshot: %v", appendErr)
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "store failed"})
			return
		}
		writeJSON(w, http.StatusAccepted, map[string]interface{}{
			"accepted":     true,
			"source_app":   req.SourceApp,
			"window_title": req.WindowTitle,
		})
		return
	}

	normalizedFmt, err := normalizeImageFormat(req.ImageFormat)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	req.ImageFormat = normalizedFmt

	cleanedBase64, imageDigest, err := validateBase64Payload(req.ImageBase64)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	req.ImageBase64 = cleanedBase64
	imageHash := hex.EncodeToString(imageDigest[:])

	if isDeniedVisionApp(req.SourceApp, c.cfg.VisionDenyApps) {
		log.Printf("Skipping Vision AI for denied source app: %s (%s)", sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
		record := storedContextSnapshot{
			CapturedAt:  req.CapturedAt,
			ReceivedAt:  time.Now().UTC().Format(time.RFC3339Nano),
			SourceApp:   req.SourceApp,
			WindowTitle: req.WindowTitle,
			Model:       "skipped_source_app",
			Messages:    nil,
		}
		if appendErr := c.appendContext(record); appendErr != nil {
			log.Printf("Failed to append context snapshot: %v", appendErr)
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "store failed"})
			return
		}
		writeJSON(w, http.StatusAccepted, map[string]interface{}{
			"accepted":     true,
			"skipped":      "denied_source_app",
			"source_app":   req.SourceApp,
			"window_title": req.WindowTitle,
		})
		return
	}

	if isLikelyNonChatWindow(req.WindowTitle) {
		log.Printf("Skipping Vision AI for non-chat window: %s (%s)", sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
		record := storedContextSnapshot{
			CapturedAt:  req.CapturedAt,
			ReceivedAt:  time.Now().UTC().Format(time.RFC3339Nano),
			SourceApp:   req.SourceApp,
			WindowTitle: req.WindowTitle,
			Model:       "skipped_non_chat",
			Messages:    nil,
		}
		if appendErr := c.appendContext(record); appendErr != nil {
			log.Printf("Failed to append context snapshot: %v", appendErr)
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "store failed"})
			return
		}
		writeJSON(w, http.StatusAccepted, map[string]interface{}{
			"accepted":     true,
			"skipped":      "non_chat_window",
			"source_app":   req.SourceApp,
			"window_title": req.WindowTitle,
		})
		return
	}

	// Enforce bounded background concurrency before reserving dedup slot or accepting.
	if c.snapshotSem != nil {
		select {
		case c.snapshotSem <- struct{}{}:
		default:
			writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "snapshot worker pool saturated"})
			return
		}
	}

	if !c.beginBackgroundTask() {
		if c.snapshotSem != nil {
			<-c.snapshotSem
		}
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "collector shutting down"})
		return
	}

	dupImage, reservedImageAt := c.reserveRecentImage(imageHash, time.Now())
	if dupImage {
		c.bgWG.Done()
		if c.snapshotSem != nil {
			<-c.snapshotSem
		}
		log.Printf("Skipping Vision AI for duplicate image hash=%s (%s / %s)", imageHash[:12], sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
		writeJSON(w, http.StatusAccepted, map[string]interface{}{
			"accepted":     true,
			"deduplicated": true,
			"source_app":   req.SourceApp,
			"window_title": req.WindowTitle,
		})
		return
	}

	// Immediately acknowledge client after background slot, shutdown gate, and dedup reservation succeeded
	writeJSON(w, http.StatusAccepted, map[string]interface{}{
		"accepted":     true,
		"source_app":   req.SourceApp,
		"window_title": req.WindowTitle,
	})

	// Process Vision AI asynchronously with cancellation bound to shutdown context
	go func() {
		defer c.bgWG.Done()
		if c.snapshotSem != nil {
			defer func() { <-c.snapshotSem }()
		}

		ctx := c.runtimeContext()
		if c.visionSem != nil {
			select {
			case c.visionSem <- struct{}{}:
				defer func() { <-c.visionSem }()
			case <-ctx.Done():
				c.releaseRecentImage(imageHash, reservedImageAt)
				log.Printf("Cancelled queued Vision AI task during shutdown for %s (%s)", sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
				return
			}
		}

		msgs, rawErr, statusCode, callErr := c.callVisionAI(ctx, req)
		c.recordVisionResult(statusCode, rawErr, callErr)
		record := storedContextSnapshot{
			CapturedAt:  req.CapturedAt,
			ReceivedAt:  time.Now().UTC().Format(time.RFC3339Nano),
			SourceApp:   req.SourceApp,
			WindowTitle: req.WindowTitle,
			Model:       c.cfg.AIModel,
			Messages:    msgs,
		}
		if callErr != nil {
			c.releaseRecentImage(imageHash, reservedImageAt)
			log.Printf("Vision AI error for %s (%s): %s", sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle), sanitizeLogValue(callErr.Error()))
			record.Error = sanitizeLogValue(callErr.Error())
			if rawErr != "" {
				record.RawResponse = truncateRunes(rawErr, maxStoredRawErrorRunes)
			}
		} else {
			log.Printf("Vision AI parsed %d messages for %s (%s)", len(msgs), sanitizeLogValue(req.SourceApp), sanitizeLogValue(req.WindowTitle))
		}
		if appendErr := c.appendContext(record); appendErr != nil {
			log.Printf("Failed to append context snapshot: %v", appendErr)
		}
	}()
}

func isLikelyNonChatWindow(title string) bool {
	t := strings.ToLower(strings.TrimSpace(title))
	if t == "" {
		return false
	}
	ignoredSubstrings := []string{
		"-文档",
		"腾讯文档",
		"微文档",
		"新建文档",
		"跳转列表",
		"选择聊天",
		"发起群聊",
		"音视频通话",
		"图片和视频",
		"添加群聊成员",
		"工作签名",
		"weworknewtipswindow",
	}
	for _, sub := range ignoredSubstrings {
		if strings.Contains(t, sub) {
			return true
		}
	}
	return false
}

func normalizeImageFormat(raw string) (string, error) {
	format := strings.ToLower(strings.TrimSpace(raw))
	switch format {
	case "", "jpeg", "jpg":
		return "jpeg", nil
	case "png":
		return "png", nil
	case "webp":
		return "webp", nil
	default:
		return "", fmt.Errorf("unsupported image_format %q (allowed: jpeg, jpg, png, webp)", raw)
	}
}

func buildVisionPrompt(windowTitle, selfIdentity string) string {
	identityClause := ""
	if strings.TrimSpace(selfIdentity) != "" {
		identityClause = fmt.Sprintf("当前用户本人身份为：%s。凡属本人发出或署名为上述任一名称的消息，一律输出 speaker=\"我\"、role=\"user\"，严禁标为 peer。", strings.TrimSpace(selfIdentity))
	}
	titleLower := strings.ToLower(windowTitle)
	if strings.Contains(titleLower, "预览") || strings.Contains(titleLower, "图片") || strings.Contains(titleLower, "preview") {
		return "这是一张在微信/企业微信图片预览窗口中查看的图片或聊天记录长截图。请仔细识别并提取图片中的所有对话、消息或关键图文记录。严格以标准 JSON 数组输出每一条消息：[{\"speaker\": \"发送人昵称或内容归属（看不清则留空字符串）\", \"role\": \"user或peer\", \"time\": \"时间（若无则填空字符串）\", \"content\": \"正文内容\"}]。" + identityClause + "若为聊天记录截图，请按对话条目提取并严格依据紧贴在气泡上方的昵称归属，不要把相邻气泡的昵称串给下一条；若为工作文档、架构或方案图，请提炼核心文字提取为条目。只输出纯 JSON，不要包含任何 markdown 解释或代码块标签。"
	}
	return "这是一张微信/企业微信聊天窗口截图。只提取主聊天区可见的连续消息气泡；忽略侧边栏会话列表、菜单、输入框。遇到引用回复、嵌入式聊天截图或转发卡片时，不要把其中的旧对话拆成独立消息条目，而是在当前消息气泡 content 末尾用“[引用: 一句话摘要]”或“[转发: 一句话摘要]”简短附注关键内容（看不清则不附注）。严格以标准 JSON 数组输出每一条消息：[{\"speaker\": \"发送人昵称\", \"role\": \"user或peer\", \"time\": \"时间（若无则填空字符串）\", \"content\": \"正文\"}]。归属规则：1) 靠右对齐的本人气泡一律输出 speaker=\"我\"、role=\"user\"；2) 靠左对齐的对方气泡一律输出 role=\"peer\"，speaker 仅取紧贴在该气泡上方的小字昵称，严禁把相邻或上一条气泡的昵称串给下一条；3) 无法确认发送人时 speaker 留空字符串，不要猜测。" + identityClause + "只输出纯 JSON，不要包含任何 markdown 解释或代码块标签。"
}

func (c *collector) callVisionAI(ctx context.Context, snapshot contextSnapshotRequest) ([]storedDialogueMessage, string, int, error) {
	if c.cfg.AIAPIKey == "" {
		return nil, "", 0, errors.New("QOLLECT_AI_API_KEY is not configured")
	}

	format, err := normalizeImageFormat(snapshot.ImageFormat)
	if err != nil {
		return nil, "", 0, err
	}
	dataURL := fmt.Sprintf("data:image/%s;base64,%s", format, snapshot.ImageBase64)
	promptText := buildVisionPrompt(snapshot.WindowTitle, c.cfg.SelfIdentity)
	zeroTemp := 0.0

	reqPayload := openAIChatRequest{
		Model:       c.cfg.AIModel,
		Temperature: &zeroTemp,
		Messages: []openAIChatMessage{
			{
				Role: "user",
				Content: []openAIMessageContent{
					{
						Type:     "image_url",
						ImageURL: &openAIImageURL{URL: dataURL},
					},
					{
						Type: "text",
						Text: promptText,
					},
				},
			},
		},
	}

	bodyBytes, err := json.Marshal(reqPayload)
	if err != nil {
		return nil, "", 0, err
	}

	endpoint := strings.TrimRight(c.cfg.AIBaseURL, "/") + "/chat/completions"
	client := c.visionClient
	if client == nil {
		client = newVisionHTTPClient()
	}

	var resp *http.Response
	var lastErr error
	var lastErrBody string
	var lastStatus int
	maxRetries := 1

	for attempt := 0; attempt <= maxRetries; attempt++ {
		if attempt > 0 {
			timer := time.NewTimer(1500 * time.Millisecond)
			select {
			case <-ctx.Done():
				timer.Stop()
				return nil, lastErrBody, lastStatus, ctx.Err()
			case <-timer.C:
			}
			log.Printf("Retrying Vision AI request (attempt %d) for %s (%s)...", attempt+1, sanitizeLogValue(snapshot.SourceApp), sanitizeLogValue(snapshot.WindowTitle))
		}

		httpReq, reqErr := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(bodyBytes))
		if reqErr != nil {
			return nil, "", 0, reqErr
		}
		httpReq.Header.Set("Content-Type", "application/json")
		httpReq.Header.Set("Authorization", "Bearer "+c.cfg.AIAPIKey)

		resp, err = client.Do(httpReq)
		if err != nil {
			lastErr = err
			lastStatus = 0
			if ctx.Err() != nil {
				return nil, lastErrBody, lastStatus, ctx.Err()
			}
			continue
		}
		if resp.StatusCode == http.StatusOK {
			lastErr = nil
			lastErrBody = ""
			lastStatus = http.StatusOK
			break
		}

		respBytes, _ := io.ReadAll(io.LimitReader(resp.Body, maxVisionErrorBodyBytes))
		resp.Body.Close()
		lastStatus = resp.StatusCode
		lastErr = fmt.Errorf("AI API returned status %d", resp.StatusCode)
		lastErrBody = sanitizeLogValue(string(respBytes))

		// Only retry for server busy (503), internal server error (500), bad gateway (502) or rate limit (429)
		if resp.StatusCode != http.StatusServiceUnavailable &&
			resp.StatusCode != http.StatusInternalServerError &&
			resp.StatusCode != http.StatusBadGateway &&
			resp.StatusCode != http.StatusTooManyRequests {
			return nil, lastErrBody, lastStatus, lastErr
		}
	}

	if lastErr != nil {
		return nil, lastErrBody, lastStatus, lastErr
	}
	defer resp.Body.Close()

	respBytes, err := io.ReadAll(io.LimitReader(resp.Body, maxVisionResponseBytes+1))
	if err != nil {
		return nil, "", lastStatus, err
	}
	if len(respBytes) > maxVisionResponseBytes {
		return nil, "", lastStatus, fmt.Errorf("AI API response exceeded %d byte limit", maxVisionResponseBytes)
	}

	var chatResp openAIChatResponse
	if err := json.Unmarshal(respBytes, &chatResp); err != nil {
		return nil, sanitizeLogValue(string(respBytes)), lastStatus, err
	}

	if len(chatResp.Choices) == 0 {
		return nil, sanitizeLogValue(string(respBytes)), lastStatus, errors.New("no response choices from AI")
	}

	rawContent := strings.TrimSpace(chatResp.Choices[0].Message.Content)
	cleanJSON := cleanDialogueJSON(rawContent)

	var messages []storedDialogueMessage
	if err := json.Unmarshal([]byte(cleanJSON), &messages); err != nil {
		return nil, rawContent, lastStatus, fmt.Errorf("parse dialogue json failed: %w", err)
	}

	return messages, "", http.StatusOK, nil
}

func sanitizeJSONStringLiterals(raw string) string {
	var sb strings.Builder
	sb.Grow(len(raw) + 16)
	inString := false
	escaped := false

	for i := 0; i < len(raw); i++ {
		b := raw[i]
		if escaped {
			sb.WriteByte(b)
			escaped = false
			continue
		}
		if b == '\\' {
			sb.WriteByte(b)
			escaped = true
			continue
		}
		if b == '"' {
			inString = !inString
			sb.WriteByte(b)
			continue
		}
		if inString {
			switch b {
			case '\n':
				sb.WriteString(`\n`)
				continue
			case '\r':
				sb.WriteString(`\r`)
				continue
			case '\t':
				sb.WriteString(`\t`)
				continue
			default:
				if b < 0x20 {
					fmt.Fprintf(&sb, `\u%04x`, b)
					continue
				}
			}
		}
		sb.WriteByte(b)
	}
	return sb.String()
}

func cleanDialogueJSON(raw string) string {
	raw = strings.TrimSpace(raw)

	// If the entire payload is already a JSON array (even if message text contains ``` code fences),
	// sanitize string literals directly instead of splitting on inner backticks.
	if strings.HasPrefix(raw, "[") && strings.HasSuffix(raw, "]") {
		candidate := sanitizeJSONStringLiterals(raw)
		if json.Valid([]byte(candidate)) {
			return candidate
		}
	}

	// Prefer an explicit fenced code block if present so commentary brackets like [note] outside
	// the fence do not corrupt the extracted JSON array slice. Use LastIndex for the closing fence
	// so code blocks inside message content do not truncate the JSON.
	if fenceStart := strings.Index(raw, "```"); fenceStart != -1 {
		afterFence := raw[fenceStart+3:]
		if nl := strings.Index(afterFence, "\n"); nl != -1 {
			inner := afterFence[nl+1:]
			if fenceEnd := strings.LastIndex(inner, "```"); fenceEnd != -1 {
				candidate := strings.TrimSpace(inner[:fenceEnd])
				if start := strings.Index(candidate, "["); start != -1 {
					if end := strings.LastIndex(candidate, "]"); end > start {
						return sanitizeJSONStringLiterals(candidate[start : end+1])
					}
				}
			}
		}
	}
	if start := strings.Index(raw, "["); start != -1 {
		if end := strings.LastIndex(raw, "]"); end > start {
			return sanitizeJSONStringLiterals(raw[start : end+1])
		}
	}
	return sanitizeJSONStringLiterals(strings.TrimSpace(raw))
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
			// Walk from right to left to pick the closest untrusted client hop appended by the proxy.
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

func (c *collector) evictOldestRateBucketLocked() {
	var oldestKey string
	var oldestTime time.Time
	first := true
	for key, entries := range c.rate {
		if len(entries) == 0 {
			delete(c.rate, key)
			return
		}
		lastSeen := entries[len(entries)-1]
		if first || lastSeen.Before(oldestTime) {
			oldestKey = key
			oldestTime = lastSeen
			first = false
		}
	}
	if !first {
		delete(c.rate, oldestKey)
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
	now := time.Now()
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
		c.pruneRateMapLocked(cutoff)
		c.lastRatePrune = now
		if len(c.rate) >= maxTrackedRateIPs {
			// Evict the stalest bucket instead of locking out all legitimate new IPs globally.
			c.evictOldestRateBucketLocked()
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

func (c *collector) appendContext(snapshot storedContextSnapshot) error {
	return c.appendJSONLine(c.cfg.ContextDir, snapshot)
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

	pruneDir := func(baseDir string) {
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

	pruneDir(c.cfg.DataDir)
	pruneDir(c.cfg.ContextDir)
}

func min(a, b int) int {
	if a < b {
		return a
	}
	return b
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
