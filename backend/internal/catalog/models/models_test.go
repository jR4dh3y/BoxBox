package models

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

type recorded struct {
	path, auth, key string
	body            map[string]any
}

func server(t *testing.T, reply func(path string, body map[string]any) (int, any)) (*httptest.Server, *[]recorded) {
	t.Helper()
	var calls []recorded
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		data, _ := io.ReadAll(r.Body)
		var body map[string]any
		_ = json.Unmarshal(data, &body)
		calls = append(calls, recorded{path: r.URL.Path, auth: r.Header.Get("Authorization"), key: r.Header.Get("X-Goog-Api-Key"), body: body})
		status, out := reply(r.URL.Path, body)
		w.WriteHeader(status)
		_ = json.NewEncoder(w).Encode(out)
	}))
	t.Cleanup(srv.Close)
	return srv, &calls
}

func TestOllamaSendsGemmaPromptsAndMediaAsMaps(t *testing.T) {
	srv, calls := server(t, func(path string, body map[string]any) (int, any) {
		switch path {
		case "/api/embed":
			n := len(body["input"].([]any))
			vectors := make([][]float32, n)
			for i := range vectors {
				vectors[i] = []float32{1, 0}
			}
			return 200, map[string]any{"embeddings": vectors, "prompt_eval_count": 7}
		case "/api/chat":
			return 200, map[string]any{"message": map[string]string{"content": " TICKET VALID 24H \n"}, "prompt_eval_count": 3, "eval_count": 4}
		}
		return 404, nil
	})
	client := New(Config{Provider: catalog.ProviderOllama, Endpoint: srv.URL}, nil)
	vectors, usage, err := client.Embed(context.Background(), []Item{
		{Purpose: Query, Text: "lisbon tram"},
		{Purpose: Document, Title: "notes.md", Text: "Buy a ticket"},
		{Purpose: Document, Media: &Media{Mime: "image/jpeg", Data: []byte{1, 2}}},
	})
	if err != nil || len(vectors) != 3 || usage.Tokens != 7 || usage.Requests != 1 {
		t.Fatalf("embed: %v %v %+v", err, vectors, usage)
	}
	input := (*calls)[0].body["input"].([]any)
	if input[0] != "task: search result | query: lisbon tram" || input[1] != "title: notes.md | text: Buy a ticket" {
		t.Fatalf("text inputs: %v", input)
	}
	if image, ok := input[2].(map[string]any); !ok || image["image"] != "AQI=" {
		t.Fatalf("image input: %v", input[2])
	}
	if (*calls)[0].body["model"] != "embeddinggemma-2" {
		t.Fatalf("default model: %v", (*calls)[0].body["model"])
	}
	text, usage, err := client.ReadImage(context.Background(), Media{Mime: "image/jpeg", Data: []byte{1}})
	if err != nil || text != "TICKET VALID 24H" || usage.Tokens != 7 {
		t.Fatalf("read: %q %+v %v", text, usage, err)
	}
	chat := (*calls)[1].body
	if chat["model"] != "gemma4:e2b" || chat["think"] != false || chat["stream"] != false {
		t.Fatalf("chat request: %v", chat)
	}
}

func TestOpenAICompatibleLearnsWhetherImagesAreAccepted(t *testing.T) {
	srv, calls := server(t, func(path string, body map[string]any) (int, any) {
		for _, item := range body["input"].([]any) {
			if _, isMap := item.(map[string]any); isMap {
				return 400, map[string]any{"error": map[string]string{"message": "input must be a string"}}
			}
		}
		return 200, map[string]any{"data": []map[string]any{{"index": 1, "embedding": []float32{0, 1}}, {"index": 0, "embedding": []float32{1, 0}}}, "usage": map[string]int{"total_tokens": 9}}
	})
	client := New(Config{Provider: catalog.ProviderOpenAI, Endpoint: srv.URL, APIKey: "sk-test"}, nil)
	vectors, usage, err := client.Embed(context.Background(), []Item{{Text: "a"}, {Text: "b"}})
	if err != nil || vectors[0][0] != 1 || vectors[1][1] != 1 || usage.Tokens != 9 {
		t.Fatalf("embed out of order: %v %v", err, vectors)
	}
	if (*calls)[0].auth != "Bearer sk-test" {
		t.Fatalf("auth header: %q", (*calls)[0].auth)
	}
	_, _, err = client.Embed(context.Background(), []Item{{Media: &Media{Mime: "image/png", Data: []byte{1}}}})
	if !errors.Is(err, ErrUnsupported) || client.Inputs().Image {
		t.Fatalf("image refusal: %v %+v", err, client.Inputs())
	}
	before := len(*calls)
	if _, _, err := client.Embed(context.Background(), []Item{{Media: &Media{Mime: "image/png", Data: []byte{1}}}}); !errors.Is(err, ErrUnsupported) || len(*calls) != before {
		t.Fatal("a refused input was sent again")
	}
}

func TestGeminiUsesItsKeyHeaderAndSmallVectors(t *testing.T) {
	srv, calls := server(t, func(path string, body map[string]any) (int, any) {
		if strings.HasSuffix(path, ":batchEmbedContents") {
			return 200, map[string]any{"embeddings": []map[string]any{{"values": []float32{1, 2}}}}
		}
		return 200, map[string]any{"candidates": []map[string]any{{"content": map[string]any{"parts": []map[string]string{{"text": "Hello"}}}}}, "usageMetadata": map[string]int{"totalTokenCount": 30}}
	})
	if err := (Config{Provider: catalog.ProviderGemini}).Validate(); !errors.Is(err, ErrNoKey) {
		t.Fatalf("no key: %v", err)
	}
	client := New(Config{Provider: catalog.ProviderGemini, Endpoint: srv.URL, APIKey: "g-key"}, nil)
	if _, _, err := client.Embed(context.Background(), []Item{{Purpose: Query, Text: "beach"}}); err != nil {
		t.Fatal(err)
	}
	call := (*calls)[0]
	request := call.body["requests"].([]any)[0].(map[string]any)
	if call.key != "g-key" || call.path != "/v1beta/models/gemini-embedding-2:batchEmbedContents" || request["taskType"] != "RETRIEVAL_QUERY" || request["outputDimensionality"] != float64(256) {
		t.Fatalf("embed call: %+v %v", call, request)
	}
	text, usage, err := client.Transcribe(context.Background(), []byte("RIFF"))
	if err != nil || text != "Hello" || usage.Tokens != 30 {
		t.Fatalf("transcribe: %q %+v %v", text, usage, err)
	}
}

func TestOnlyMatryoshkaModelsAreShortened(t *testing.T) {
	long := make([]float32, 768)
	for i := range long {
		long[i] = 1
	}
	srv, _ := server(t, func(path string, body map[string]any) (int, any) {
		if path == "/api/embed" {
			return 200, map[string]any{"embeddings": [][]float32{long}}
		}
		return 200, map[string]any{"data": []map[string]any{{"index": 0, "embedding": long}}}
	})
	cases := []struct {
		cfg   Config
		dims  int
		space string
	}{
		{Config{Provider: catalog.ProviderOllama, Endpoint: srv.URL}, 256, "ollama/embeddinggemma-2/256"},
		{Config{Provider: catalog.ProviderOpenAI, Endpoint: srv.URL, EmbedModel: "unsloth/EmbeddingGemma-2-GGUF"}, 256, "openai/unsloth/EmbeddingGemma-2-GGUF/256"},
		{Config{Provider: catalog.ProviderOpenAI, Endpoint: srv.URL, EmbedModel: "BAAI/bge-m3"}, 768, "openai/BAAI/bge-m3"},
	}
	for _, c := range cases {
		vectors, _, err := New(c.cfg, nil).Embed(context.Background(), []Item{{Text: "x"}})
		if err != nil || len(vectors[0]) != c.dims || c.cfg.VectorModel() != c.space {
			t.Errorf("%s: %v, %d values, space %q", c.cfg.EmbedModel, err, len(vectors[0]), c.cfg.VectorModel())
		}
	}
}

func TestKeysNeverFollowARedirectToAnotherHost(t *testing.T) {
	var leaked bool
	other := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		leaked = r.Header.Get("Authorization") != "" || r.Header.Get("X-Goog-Api-Key") != ""
	}))
	defer other.Close()
	redirect := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, other.URL+"/v1/embeddings", http.StatusTemporaryRedirect)
	}))
	defer redirect.Close()
	client := New(Config{Provider: catalog.ProviderOpenAI, Endpoint: redirect.URL, APIKey: "sk-secret"}, nil)
	if _, _, err := client.Embed(context.Background(), []Item{{Text: "x"}}); err == nil {
		t.Fatal("a redirect answered")
	}
	if leaked {
		t.Fatal("the API key followed a redirect to another host")
	}
}

func TestWhereSaysWhereDataGoes(t *testing.T) {
	cases := map[string]Destination{
		"http://localhost:11434":     ThisServer,
		"http://127.0.0.1:11434":     ThisServer,
		"http://192.168.1.20:11434":  LocalNetwork,
		"http://100.101.1.2:11434":   LocalNetwork,
		"http://ollama:11434":        LocalNetwork,
		"http://gpu.home.arpa:8000":  LocalNetwork,
		"https://api.example.com/v1": Internet,
		"http://8.8.8.8":             Internet,
	}
	for endpoint, want := range cases {
		if got, _ := (Config{Provider: catalog.ProviderOpenAI, Endpoint: endpoint}).Where(); got != want {
			t.Errorf("%s: %s, want %s", endpoint, got, want)
		}
	}
	if err := (Config{Provider: catalog.ProviderOllama, Endpoint: "ftp://x"}).Validate(); !errors.Is(err, ErrConfig) {
		t.Fatalf("bad scheme: %v", err)
	}
}
