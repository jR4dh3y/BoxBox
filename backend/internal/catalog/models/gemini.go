package models

import (
	"context"
	"encoding/base64"
	"fmt"
	"net/http"
	"net/url"
	"strings"
)

// gemini is Google's hosted Gemini API. Its embedding model takes text,
// images, audio, video and PDFs in one call.
type gemini struct{ base }

// embedDimensions keeps hosted vectors as small as EmbeddingGemma's.
const embedDimensions = 768

func (g *gemini) auth() http.Header { return http.Header{"X-Goog-Api-Key": {g.cfg.APIKey}} }

func (g *gemini) model(name string) string {
	return g.cfg.Endpoint + "/v1beta/models/" + url.PathEscape(name)
}

func (g *gemini) Inputs() Inputs { return Inputs{Image: true, Audio: true} }

type geminiPart struct {
	Text       string        `json:"text,omitempty"`
	InlineData *geminiInline `json:"inline_data,omitempty"`
}

type geminiInline struct {
	MimeType string `json:"mime_type"`
	Data     string `json:"data"`
}

func inline(m Media) *geminiInline {
	return &geminiInline{MimeType: m.Mime, Data: base64.StdEncoding.EncodeToString(m.Data)}
}

func (g *gemini) Embed(ctx context.Context, items []Item) ([][]float32, Usage, error) {
	requests := make([]map[string]any, len(items))
	for i, item := range items {
		var parts []geminiPart
		if item.Text != "" || item.Media == nil {
			parts = append(parts, geminiPart{Text: item.Text})
		}
		if item.Media != nil {
			parts = append(parts, geminiPart{InlineData: inline(*item.Media)})
		}
		task := "RETRIEVAL_DOCUMENT"
		if item.Purpose == Query {
			task = "RETRIEVAL_QUERY"
		}
		request := map[string]any{
			"model":                "models/" + g.cfg.EmbedModel,
			"content":              map[string]any{"parts": parts},
			"taskType":             task,
			"outputDimensionality": embedDimensions,
		}
		if item.Title != "" && item.Purpose == Document {
			request["title"] = item.Title
		}
		requests[i] = request
	}
	var reply struct {
		Embeddings []struct {
			Values []float32 `json:"values"`
		} `json:"embeddings"`
	}
	sent, err := g.post(ctx, g.model(g.cfg.EmbedModel)+":batchEmbedContents", g.auth(), map[string]any{"requests": requests}, &reply)
	usage := Usage{Requests: 1, Bytes: sent}
	if err != nil {
		return nil, usage, err
	}
	if len(reply.Embeddings) != len(items) {
		return nil, usage, fmt.Errorf("asked for %d vectors, got %d", len(items), len(reply.Embeddings))
	}
	vectors := make([][]float32, len(items))
	for i, e := range reply.Embeddings {
		vectors[i] = e.Values
	}
	return vectors, usage, nil
}

func (g *gemini) generate(ctx context.Context, prompt string, media Media) (string, Usage, error) {
	body := map[string]any{
		"contents":         []map[string]any{{"parts": []geminiPart{{Text: prompt}, {InlineData: inline(media)}}}},
		"generationConfig": map[string]any{"temperature": 0},
	}
	var reply struct {
		Candidates []struct {
			Content struct {
				Parts []struct {
					Text string `json:"text"`
				} `json:"parts"`
			} `json:"content"`
		} `json:"candidates"`
		UsageMetadata struct {
			Total int64 `json:"totalTokenCount"`
		} `json:"usageMetadata"`
	}
	sent, err := g.post(ctx, g.model(g.cfg.ReadModel)+":generateContent", g.auth(), body, &reply)
	usage := Usage{Requests: 1, Bytes: sent, Tokens: reply.UsageMetadata.Total}
	if err != nil || len(reply.Candidates) == 0 {
		return "", usage, err
	}
	var text strings.Builder
	for _, part := range reply.Candidates[0].Content.Parts {
		text.WriteString(part.Text)
	}
	return strings.TrimSpace(text.String()), usage, nil
}

func (g *gemini) ReadImage(ctx context.Context, image Media) (string, Usage, error) {
	return g.generate(ctx, ReadPrompt, image)
}

func (g *gemini) Transcribe(ctx context.Context, wav []byte) (string, Usage, error) {
	return g.generate(ctx, TranscribePrompt, Media{Mime: "audio/wav", Data: wav})
}

func (g *gemini) Check(ctx context.Context) (Check, error) {
	var check Check
	for _, name := range []string{g.cfg.EmbedModel, g.cfg.ReadModel} {
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, g.model(name), nil)
		if err != nil {
			return check, err
		}
		for key, values := range g.auth() {
			req.Header[key] = values
		}
		err = g.do(req, nil)
		if status, ok := err.(*StatusError); ok && status.Code == http.StatusNotFound {
			continue
		}
		if err != nil {
			return check, err
		}
		check.Models = append(check.Models, name)
		if name == g.cfg.EmbedModel {
			check.EmbedFound = true
		} else {
			check.ReadFound = true
		}
	}
	return check, nil
}
