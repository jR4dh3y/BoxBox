package models

import (
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"sync"
)

// openAI talks to any server with OpenAI's API: vLLM, SGLang, LM Studio,
// llama.cpp, LocalAI, or OpenAI itself.
type openAI struct {
	base

	// images is learned from the first image sent: SGLang and vLLM embed
	// {"image": URL} items, other servers refuse them.
	mu     sync.Mutex
	images *bool
}

func (o *openAI) auth() http.Header {
	if o.cfg.APIKey == "" {
		return nil
	}
	return http.Header{"Authorization": {"Bearer " + o.cfg.APIKey}}
}

func (o *openAI) Inputs() Inputs {
	o.mu.Lock()
	defer o.mu.Unlock()
	return Inputs{Image: o.images == nil || *o.images}
}

func dataURL(m *Media) string {
	return "data:" + m.Mime + ";base64," + base64.StdEncoding.EncodeToString(m.Data)
}

func (o *openAI) Embed(ctx context.Context, items []Item) ([][]float32, Usage, error) {
	inputs := make([]any, len(items))
	hasImage := false
	for i, item := range items {
		switch {
		case item.Media == nil:
			inputs[i] = gemmaText(item)
		case strings.HasPrefix(item.Media.Mime, "image/"):
			hasImage = true
			entry := map[string]string{"image": dataURL(item.Media)}
			if item.Text != "" {
				entry["text"] = gemmaText(item)
			}
			inputs[i] = entry
		default:
			return nil, Usage{}, ErrUnsupported
		}
	}
	if hasImage && !o.Inputs().Image {
		return nil, Usage{}, ErrUnsupported
	}
	var reply struct {
		Data []struct {
			Index     int       `json:"index"`
			Embedding []float32 `json:"embedding"`
		} `json:"data"`
		Usage struct {
			Total int64 `json:"total_tokens"`
		} `json:"usage"`
	}
	sent, err := o.post(ctx, o.cfg.Endpoint+"/v1/embeddings", o.auth(), map[string]any{"model": o.cfg.EmbedModel, "input": inputs}, &reply)
	usage := Usage{Requests: 1, Bytes: sent, Tokens: reply.Usage.Total}
	if hasImage {
		var status *StatusError
		refused := errors.As(err, &status) && status.Code == http.StatusBadRequest
		if err == nil || refused {
			accepted := err == nil
			o.mu.Lock()
			o.images = &accepted
			o.mu.Unlock()
		}
		if refused {
			return nil, usage, ErrUnsupported
		}
	}
	if err != nil {
		return nil, usage, err
	}
	vectors := make([][]float32, len(items))
	for _, d := range reply.Data {
		if d.Index >= 0 && d.Index < len(vectors) {
			vectors[d.Index] = d.Embedding
		}
	}
	for _, v := range vectors {
		if v == nil {
			return nil, usage, fmt.Errorf("asked for %d vectors, got %d", len(items), len(reply.Data))
		}
	}
	return o.cfg.shorten(vectors), usage, nil
}

func (o *openAI) ReadImage(ctx context.Context, image Media) (string, Usage, error) {
	if o.cfg.ReadModel == "" {
		return "", Usage{}, ErrUnsupported
	}
	body := map[string]any{
		"model":       o.cfg.ReadModel,
		"temperature": 0,
		"messages": []map[string]any{{"role": "user", "content": []map[string]any{
			{"type": "text", "text": ReadPrompt},
			{"type": "image_url", "image_url": map[string]string{"url": dataURL(&image)}},
		}}},
	}
	var reply struct {
		Choices []struct {
			Message struct {
				Content string `json:"content"`
			} `json:"message"`
		} `json:"choices"`
		Usage struct {
			Total int64 `json:"total_tokens"`
		} `json:"usage"`
	}
	sent, err := o.post(ctx, o.cfg.Endpoint+"/v1/chat/completions", o.auth(), body, &reply)
	usage := Usage{Requests: 1, Bytes: sent, Tokens: reply.Usage.Total}
	if err != nil || len(reply.Choices) == 0 {
		return "", usage, err
	}
	return strings.TrimSpace(reply.Choices[0].Message.Content), usage, nil
}

func (o *openAI) Transcribe(ctx context.Context, wav []byte) (string, Usage, error) {
	if o.cfg.ReadModel == "" {
		return "", Usage{}, ErrUnsupported
	}
	return transcribe(ctx, o.base, o.cfg.Endpoint+"/v1/audio/transcriptions", o.auth(), wav)
}

func (o *openAI) Check(ctx context.Context) (Check, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, o.cfg.Endpoint+"/v1/models", nil)
	if err != nil {
		return Check{}, err
	}
	for key, values := range o.auth() {
		req.Header[key] = values
	}
	var reply struct {
		Data []struct {
			ID string `json:"id"`
		} `json:"data"`
	}
	if err := o.do(req, &reply); err != nil {
		return Check{}, err
	}
	var check Check
	for _, m := range reply.Data {
		check.Models = append(check.Models, m.ID)
		check.EmbedFound = check.EmbedFound || m.ID == o.cfg.EmbedModel
		check.ReadFound = check.ReadFound || (o.cfg.ReadModel != "" && m.ID == o.cfg.ReadModel)
	}
	return check, nil
}
