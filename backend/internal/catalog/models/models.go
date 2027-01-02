// Package models talks to the processor the owner chose: a model server they
// run (Ollama or any OpenAI-compatible server) or the Gemini API. Nothing in
// BoxBox runs a model itself.
package models

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

// Config names a processor and its models. APIKey comes only from the
// server's configuration file or environment, never from the browser.
type Config struct {
	Provider   catalog.Provider
	Endpoint   string
	EmbedModel string
	ReadModel  string
	APIKey     string
}

// Defaults fills in each provider's usual endpoint and models.
func (c Config) Defaults() Config {
	switch c.Provider {
	case catalog.ProviderOllama:
		c.Endpoint = firstNonEmpty(c.Endpoint, "http://localhost:11434")
		c.EmbedModel = firstNonEmpty(c.EmbedModel, "embeddinggemma-2")
		c.ReadModel = firstNonEmpty(c.ReadModel, "gemma4:e2b")
	case catalog.ProviderOpenAI:
		c.EmbedModel = firstNonEmpty(c.EmbedModel, "google/embeddinggemma-2")
	case catalog.ProviderGemini:
		c.Endpoint = firstNonEmpty(c.Endpoint, "https://generativelanguage.googleapis.com")
		c.EmbedModel = firstNonEmpty(c.EmbedModel, "gemini-embedding-2")
		c.ReadModel = firstNonEmpty(c.ReadModel, "gemini-flash-latest")
	}
	c.Endpoint = strings.TrimRight(c.Endpoint, "/")
	return c
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

// Key identifies where data goes, for consent and usage: consent given for
// one server does not carry over to another.
func (c Config) Key() string {
	c = c.Defaults()
	if c.Provider == catalog.ProviderOff {
		return ""
	}
	return string(c.Provider) + "|" + c.Endpoint
}

// VectorModel names the vector space, so vectors from two models, or two
// lengths of one model, never mix.
func (c Config) VectorModel() string {
	c = c.Defaults()
	name := string(c.Provider) + "/" + c.EmbedModel
	if d := c.dimensions(); d > 0 {
		name += "/" + strconv.Itoa(d)
	}
	return name
}

// searchDimensions is how much of a Matryoshka embedding BoxBox keeps. At
// 100,000 files a search by meaning reads 26 MB instead of 77 MB and takes
// 212 ms instead of 521 ms, for about 1.5 points of retrieval quality.
const searchDimensions = 256

// dimensions is how many leading values to keep, or 0 for all of them. Only
// models trained to be cut short are cut: EmbeddingGemma and Gemini's.
func (c Config) dimensions() int {
	if c.Provider == catalog.ProviderGemini || strings.Contains(strings.ToLower(c.EmbedModel), "embeddinggemma") {
		return searchDimensions
	}
	return 0
}

// shorten keeps the leading dimensions the configuration asks for. The store
// scales every vector back to unit length.
func (c Config) shorten(vectors [][]float32) [][]float32 {
	d := c.dimensions()
	for i, v := range vectors {
		if d > 0 && len(v) > d {
			vectors[i] = v[:d]
		}
	}
	return vectors
}

// Validate checks an owner's choice before it is saved.
func (c Config) Validate() error {
	if !c.Provider.Valid() {
		return fmt.Errorf("%w: unknown provider %q", ErrConfig, c.Provider)
	}
	if c.Provider == catalog.ProviderOff {
		return nil
	}
	c = c.Defaults()
	if c.Endpoint == "" {
		return fmt.Errorf("%w: an address is required", ErrConfig)
	}
	u, err := url.Parse(c.Endpoint)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" {
		return fmt.Errorf("%w: the address must look like http://host:port", ErrConfig)
	}
	for _, model := range []string{c.EmbedModel, c.ReadModel} {
		if len(model) > 200 || strings.ContainsAny(model, "\x00\n\r") {
			return fmt.Errorf("%w: invalid model name", ErrConfig)
		}
	}
	if c.Provider == catalog.ProviderGemini && c.APIKey == "" {
		return ErrNoKey
	}
	return nil
}

var (
	ErrConfig = errors.New("invalid processor settings")
	// ErrNoKey means a hosted API was chosen without a key in the server's settings.
	ErrNoKey = errors.New("this processor needs an API key in the server's configuration")
	// ErrUnsupported means the model does not take this kind of input.
	ErrUnsupported = errors.New("the model does not accept this input")
)

// Destination says where a processor sits, for the "leaves this server" list.
type Destination string

const (
	ThisServer   Destination = "this-server"
	LocalNetwork Destination = "local-network"
	Internet     Destination = "internet"
)

// Where classifies the processor's address by its host.
func (c Config) Where() (Destination, string) {
	c = c.Defaults()
	u, err := url.Parse(c.Endpoint)
	if err != nil || u.Host == "" {
		return Internet, c.Endpoint
	}
	host := u.Hostname()
	if host == "localhost" {
		return ThisServer, u.Host
	}
	if ip := net.ParseIP(host); ip != nil {
		switch {
		case ip.IsLoopback():
			return ThisServer, u.Host
		case ip.IsPrivate(), ip.IsLinkLocalUnicast(), isSharedAddress(ip):
			return LocalNetwork, u.Host
		}
		return Internet, u.Host
	}
	// A name without dots is a container on the same Compose network, or a LAN name.
	if !strings.Contains(host, ".") || strings.HasSuffix(host, ".local") || strings.HasSuffix(host, ".lan") || strings.HasSuffix(host, ".home.arpa") || strings.HasSuffix(host, ".ts.net") {
		return LocalNetwork, u.Host
	}
	return Internet, u.Host
}

// isSharedAddress covers 100.64.0.0/10, which Tailscale uses.
func isSharedAddress(ip net.IP) bool {
	v4 := ip.To4()
	return v4 != nil && v4[0] == 100 && v4[1]&0xc0 == 64
}

// Media is a file's bytes as a model takes them.
type Media struct {
	Mime string
	Data []byte
}

// Purpose says how text is meant: a search, or a document to be found.
type Purpose int

const (
	Document Purpose = iota
	Query
)

// Item is one thing to embed.
type Item struct {
	Purpose Purpose
	Title   string
	Text    string
	Media   *Media
}

// Usage is what one call cost, as the processor reports it.
type Usage struct {
	Requests int64
	Tokens   int64
	Bytes    int64
}

func (u *Usage) Add(o Usage) {
	u.Requests += o.Requests
	u.Tokens += o.Tokens
	u.Bytes += o.Bytes
}

// Inputs says what the search model accepts besides text.
type Inputs struct {
	Image bool
	Audio bool
}

// Client is one processor.
type Client interface {
	Embed(ctx context.Context, items []Item) ([][]float32, Usage, error)
	// ReadImage returns the words in a picture or a scanned page.
	ReadImage(ctx context.Context, image Media) (string, Usage, error)
	// Transcribe returns the words spoken in a 16 kHz mono WAV.
	Transcribe(ctx context.Context, wav []byte) (string, Usage, error)
	Inputs() Inputs
	// Check asks the processor which of the configured models it has.
	Check(ctx context.Context) (Check, error)
}

// Check is what a processor said about the configured models.
type Check struct {
	EmbedFound bool     `json:"embedFound"`
	ReadFound  bool     `json:"readFound"`
	Models     []string `json:"models,omitempty"`
}

// New returns the client for a validated configuration, or nil for off.
func New(c Config, transport http.RoundTripper) Client {
	c = c.Defaults()
	client := &http.Client{Transport: transport, Timeout: 5 * time.Minute, CheckRedirect: sameHost}
	base := base{cfg: c, http: client}
	switch c.Provider {
	case catalog.ProviderOllama:
		return &ollama{base}
	case catalog.ProviderOpenAI:
		return &openAI{base: base}
	case catalog.ProviderGemini:
		return &gemini{base}
	}
	return nil
}

// sameHost refuses redirects to another host, so an API key never follows one.
func sameHost(req *http.Request, via []*http.Request) error {
	if len(via) >= 3 || req.URL.Host != via[0].URL.Host {
		return http.ErrUseLastResponse
	}
	return nil
}

// ReadPrompt asks for the words in an image and nothing else.
const ReadPrompt = "Write out all the text in this image exactly as it appears, in reading order. Keep line breaks. Reply with only the text. If there is no text, reply with nothing."

// TranscribePrompt asks for the words spoken in a recording.
const TranscribePrompt = "Transcribe the audio exactly as spoken. Output only the spoken words."

type base struct {
	cfg  Config
	http *http.Client
}

const maxResponse = 64 << 20

// post sends JSON and decodes the reply. It returns the request's size.
func (b base) post(ctx context.Context, url string, header http.Header, body, reply any) (int64, error) {
	data, err := json.Marshal(body)
	if err != nil {
		return 0, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(data))
	if err != nil {
		return 0, err
	}
	req.Header.Set("Content-Type", "application/json")
	for key, values := range header {
		req.Header[key] = values
	}
	return int64(len(data)), b.do(req, reply)
}

func (b base) do(req *http.Request, reply any) error {
	resp, err := b.http.Do(req)
	if err != nil {
		if errors.Is(err, context.Canceled) {
			return err
		}
		return fmt.Errorf("%w: %v", ErrUnreachable, err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxResponse))
	if err != nil {
		if errors.Is(err, context.Canceled) {
			return err
		}
		return fmt.Errorf("%w: %v", ErrUnreachable, err)
	}
	if resp.StatusCode != http.StatusOK {
		return &StatusError{Code: resp.StatusCode, Message: errorMessage(body)}
	}
	if reply == nil {
		return nil
	}
	if err := json.Unmarshal(body, reply); err != nil {
		return fmt.Errorf("unexpected reply: %w", err)
	}
	return nil
}

// ErrUnreachable means the processor did not answer.
var ErrUnreachable = errors.New("the processor did not answer")

// StatusError is a processor's refusal.
type StatusError struct {
	Code    int
	Message string
}

func (e *StatusError) Error() string {
	if e.Message == "" {
		return fmt.Sprintf("the processor answered %d", e.Code)
	}
	return fmt.Sprintf("the processor answered %d: %s", e.Code, e.Message)
}

// Permanent reports whether retrying cannot help: the request itself was refused.
func (e *StatusError) Permanent() bool {
	return e.Code >= 400 && e.Code < 500 && e.Code != http.StatusTooManyRequests && e.Code != http.StatusRequestTimeout
}

func errorMessage(body []byte) string {
	var shaped struct {
		Error any `json:"error"`
	}
	if json.Unmarshal(body, &shaped) == nil {
		switch e := shaped.Error.(type) {
		case string:
			return trim(e)
		case map[string]any:
			if m, ok := e["message"].(string); ok {
				return trim(m)
			}
		}
	}
	return trim(string(body))
}

func trim(s string) string {
	s = strings.TrimSpace(s)
	if len(s) > 300 {
		s = s[:300]
	}
	return s
}

// gemmaText formats text the way EmbeddingGemma was trained to read it.
func gemmaText(item Item) string {
	if item.Purpose == Query {
		return "task: search result | query: " + item.Text
	}
	title := item.Title
	if title == "" {
		title = "none"
	}
	return "title: " + title + " | text: " + item.Text
}
