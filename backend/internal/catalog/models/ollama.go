package models

import (
	"bytes"
	"context"
	"encoding/base64"
	"fmt"
	"mime/multipart"
	"net/http"
	"strings"
)

// ollama uses Ollama's own API for embeddings, which takes images and audio,
// and for reading images, where thinking can be turned off. Speech goes to
// its OpenAI-compatible transcription endpoint.
type ollama struct{ base }

func (o *ollama) Inputs() Inputs { return Inputs{Image: true, Audio: true} }

func (o *ollama) Embed(ctx context.Context, items []Item) ([][]float32, Usage, error) {
	inputs := make([]any, len(items))
	for i, item := range items {
		switch {
		case item.Media == nil:
			inputs[i] = gemmaText(item)
		case strings.HasPrefix(item.Media.Mime, "image/"):
			entry := map[string]string{"image": base64.StdEncoding.EncodeToString(item.Media.Data)}
			if item.Text != "" {
				entry["text"] = gemmaText(item)
			}
			inputs[i] = entry
		case strings.HasPrefix(item.Media.Mime, "audio/"):
			inputs[i] = map[string]string{"audio": base64.StdEncoding.EncodeToString(item.Media.Data)}
		default:
			return nil, Usage{}, ErrUnsupported
		}
	}
	var reply struct {
		Embeddings [][]float32 `json:"embeddings"`
		Tokens     int64       `json:"prompt_eval_count"`
	}
	sent, err := o.post(ctx, o.cfg.Endpoint+"/api/embed", nil, map[string]any{"model": o.cfg.EmbedModel, "input": inputs, "truncate": true}, &reply)
	usage := Usage{Requests: 1, Bytes: sent, Tokens: reply.Tokens}
	if err != nil {
		return nil, usage, err
	}
	if len(reply.Embeddings) != len(items) {
		return nil, usage, fmt.Errorf("asked for %d vectors, got %d", len(items), len(reply.Embeddings))
	}
	return o.cfg.shorten(reply.Embeddings), usage, nil
}

func (o *ollama) ReadImage(ctx context.Context, image Media) (string, Usage, error) {
	if o.cfg.ReadModel == "" {
		return "", Usage{}, ErrUnsupported
	}
	var reply struct {
		Message struct {
			Content string `json:"content"`
		} `json:"message"`
		Prompt int64 `json:"prompt_eval_count"`
		Eval   int64 `json:"eval_count"`
	}
	body := map[string]any{
		"model":    o.cfg.ReadModel,
		"stream":   false,
		"think":    false,
		"options":  map[string]any{"temperature": 0},
		"messages": []map[string]any{{"role": "user", "content": ReadPrompt, "images": []string{base64.StdEncoding.EncodeToString(image.Data)}}},
	}
	sent, err := o.post(ctx, o.cfg.Endpoint+"/api/chat", nil, body, &reply)
	usage := Usage{Requests: 1, Bytes: sent, Tokens: reply.Prompt + reply.Eval}
	return strings.TrimSpace(reply.Message.Content), usage, err
}

func (o *ollama) Transcribe(ctx context.Context, wav []byte) (string, Usage, error) {
	if o.cfg.ReadModel == "" {
		return "", Usage{}, ErrUnsupported
	}
	return transcribe(ctx, o.base, o.cfg.Endpoint+"/v1/audio/transcriptions", nil, wav)
}

// transcribe posts a WAV to an OpenAI-style transcription endpoint.
func transcribe(ctx context.Context, b base, url string, header http.Header, wav []byte) (string, Usage, error) {
	var body bytes.Buffer
	form := multipart.NewWriter(&body)
	_ = form.WriteField("model", b.cfg.ReadModel)
	_ = form.WriteField("response_format", "json")
	part, err := form.CreateFormFile("file", "audio.wav")
	if err != nil {
		return "", Usage{}, err
	}
	_, _ = part.Write(wav)
	if err := form.Close(); err != nil {
		return "", Usage{}, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(body.Bytes()))
	if err != nil {
		return "", Usage{}, err
	}
	req.Header.Set("Content-Type", form.FormDataContentType())
	for key, values := range header {
		req.Header[key] = values
	}
	var reply struct {
		Text string `json:"text"`
	}
	usage := Usage{Requests: 1, Bytes: int64(body.Len())}
	err = b.do(req, &reply)
	return strings.TrimSpace(reply.Text), usage, err
}

func (o *ollama) Check(ctx context.Context) (Check, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, o.cfg.Endpoint+"/api/tags", nil)
	if err != nil {
		return Check{}, err
	}
	var reply struct {
		Models []struct {
			Name string `json:"name"`
		} `json:"models"`
	}
	if err := o.do(req, &reply); err != nil {
		return Check{}, err
	}
	var check Check
	for _, m := range reply.Models {
		check.Models = append(check.Models, m.Name)
		check.EmbedFound = check.EmbedFound || sameModel(m.Name, o.cfg.EmbedModel)
		check.ReadFound = check.ReadFound || sameModel(m.Name, o.cfg.ReadModel)
	}
	return check, nil
}

// sameModel treats "name" and "name:latest" as one model, as Ollama does.
func sameModel(have, want string) bool {
	if want == "" {
		return false
	}
	if !strings.Contains(want, ":") {
		want += ":latest"
	}
	if !strings.Contains(have, ":") {
		have += ":latest"
	}
	return have == want
}
