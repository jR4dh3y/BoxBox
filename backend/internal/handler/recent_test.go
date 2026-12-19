package handler

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

func TestRecentRoutes(t *testing.T) {
	fs := filesystem.NewMemMapFS()
	for _, name := range []string{"a.txt", "b.txt"} {
		if err := fs.WriteFile("/srv/media/"+name, []byte(name), 0644); err != nil {
			t.Fatal(err)
		}
	}
	store := service.NewRecentStore(fs, "/data")
	recent := service.NewRecentFiles(store, fs, []model.MountPoint{{Name: "media", Path: "/srv/media"}})
	router := chi.NewRouter()
	router.Route("/api/v1/recent", NewRecentHandler(recent).RegisterRoutes)
	send := func(username, method, body string) *httptest.ResponseRecorder {
		recorder := httptest.NewRecorder()
		router.ServeHTTP(recorder, newShareManagementRequestForUser(username, method, "/api/v1/recent", strings.NewReader(body)))
		return recorder
	}

	for _, tc := range []struct {
		name, username, method, body string
		status                       int
	}{
		{"unauthenticated", "", http.MethodGet, "", http.StatusUnauthorized},
		{"record", "alice", http.MethodPost, `{"paths":["media/a.txt","media/b.txt"]}`, http.StatusNoContent},
		{"outside the mounts", "alice", http.MethodPost, `{"paths":["etc/passwd"]}`, http.StatusForbidden},
		{"missing file", "alice", http.MethodPost, `{"paths":["media/c.txt"]}`, http.StatusNotFound},
		{"no paths", "alice", http.MethodPost, `{"paths":[]}`, http.StatusBadRequest},
		{"unknown field", "alice", http.MethodPost, `{"path":"media/a.txt"}`, http.StatusBadRequest},
	} {
		if recorder := send(tc.username, tc.method, tc.body); recorder.Code != tc.status {
			t.Fatalf("%s: status = %d, want %d: %s", tc.name, recorder.Code, tc.status, recorder.Body.String())
		}
	}

	recorder := send("alice", http.MethodGet, "")
	var response model.RecentFilesResponse
	if err := json.Unmarshal(recorder.Body.Bytes(), &response); err != nil || recorder.Code != http.StatusOK {
		t.Fatalf("GET = %d %s, %v", recorder.Code, recorder.Body.String(), err)
	}
	if len(response.Files) != 2 || response.Files[0].Path != "media/b.txt" || response.Files[0].Name != "b.txt" || response.Files[1].Path != "media/a.txt" {
		t.Fatalf("files = %+v, want b.txt then a.txt", response.Files)
	}
	if !strings.Contains(recorder.Body.String(), `"usedAt"`) || !strings.Contains(recorder.Body.String(), `"modTime"`) {
		t.Fatalf("response lacks usedAt or file fields: %s", recorder.Body.String())
	}
	if body := send("bob", http.MethodGet, "").Body.String(); !strings.Contains(body, `"files":[]`) {
		t.Fatalf("bob sees %s, want an empty list", body)
	}

	if recorder := send("alice", http.MethodDelete, ""); recorder.Code != http.StatusNoContent {
		t.Fatalf("DELETE = %d", recorder.Code)
	}
	if body := send("alice", http.MethodGet, "").Body.String(); !strings.Contains(body, `"files":[]`) {
		t.Fatalf("after DELETE = %s", body)
	}
}
