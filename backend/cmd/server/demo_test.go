package main

import (
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"golang.org/x/time/rate"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"
)

func TestPublicDemo(t *testing.T) {
	samples := t.TempDir()
	os.WriteFile(samples+"/sample.txt", []byte("sample"), 0600)
	d := &demoSite{sessions: make(map[string]*sandbox), starts: rate.NewLimiter(rate.Inf, 5), samples: samples, duration: time.Minute}
	defer func() {
		d.mu.Lock()
		defer d.mu.Unlock()
		for _, s := range d.sessions {
			s.cancel()
		}
	}()
	call := func(cookie *http.Cookie, method, path, body string, code int) *httptest.ResponseRecorder {
		t.Helper()
		r := httptest.NewRequest(method, path, strings.NewReader(body))
		if cookie != nil {
			r.AddCookie(cookie)
		}
		if strings.Contains(path, "stream/upload") {
			for key, val := range map[string]string{"Upload-ID": "test123", "Chunk-Index": "0", "Total-Chunks": "1", "Chunk-Size": "5", "Total-Size": "5", "Checksum": fmt.Sprintf("%x", sha256.Sum256([]byte(body))), "Create-Only": "true"} {
				r.Header.Set("X-"+key, val)
			}
		} else {
			r.Header.Set("Content-Type", "application/json")
		}
		w := httptest.NewRecorder()
		d.ServeHTTP(w, r)
		if w.Code != code {
			t.Fatalf("%s %s: %d %s", method, path, w.Code, w.Body.String())
		}
		return w
	}
	a := call(nil, "POST", "/start", "", 303).Result().Cookies()[0]
	b := call(nil, "POST", "/start", "", 303).Result().Cookies()[0]
	s := d.sessions[a.Value]
	call(a, "GET", "/api/v1/files/list/Home", "", 200)
	call(a, "POST", "/api/v1/stream/upload/Home/probe.txt", "hello", 201)
	download := "/api/v1/stream/download/Home/probe.txt"
	if call(a, "GET", download, "", 200).Body.String() != "hello" {
		t.Fatal("upload mismatch")
	}
	call(b, "GET", download, "", 404)
	call(nil, "GET", download, "", 404)
	w := call(a, "POST", "/api/v1/shares", `{"path":"Home/probe.txt","permissions":{"view":true,"download":true}}`, 201)
	var link struct{ Token string }
	if err := json.Unmarshal(w.Body.Bytes(), &link); err != nil || link.Token == "" {
		t.Fatal(w.Body.String())
	}
	share := "/api/v1/share/" + link.Token + "/download"
	if call(nil, "GET", share, "", 200).Body.String() != "hello" {
		t.Fatal("share mismatch")
	}
	for i := 0; i < 3; i++ {
		call(nil, "POST", "/start", "", 303)
	}
	if !strings.Contains(call(nil, "POST", "/start", "", 200).Body.String(), "busy") {
		t.Fatal("session limit")
	}
	s.uploads.Store(4)
	call(a, "POST", "/api/v1/stream/upload/Home/other.txt", "hello", 413)
	s.cancel()
	for end := time.Now().Add(3 * time.Second); time.Now().Before(end); {
		if _, err := os.Stat(s.root); os.IsNotExist(err) {
			break
		}
		time.Sleep(time.Millisecond)
	}
	if _, err := os.Stat(s.root); !os.IsNotExist(err) {
		t.Fatal("workspace still present")
	}
	call(nil, "GET", share, "", 404)
	call(a, "GET", download, "", 404)
	call(b, "GET", "/api/v1/files/list/Home", "", 200)
}
