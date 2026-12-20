package handler

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

func TestCreateSymlinkValidatesItsTargetAndListsTheLinkItself(t *testing.T) {
	home := t.TempDir()
	if err := os.Mkdir(filepath.Join(home, "photos"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(t.TempDir(), filepath.Join(home, "escape")); err != nil {
		t.Fatal(err)
	}
	other := t.TempDir()
	if err := os.WriteFile(filepath.Join(other, "b.txt"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	fileSvc := service.NewFileService(filesystem.NewOsFS(), service.FileServiceConfig{
		MountPoints: []model.MountPoint{{Name: "home", Path: home}, {Name: "other", Path: other}},
	})
	router := createFileTestRouter(NewFileHandler(fileSvc))
	post := func(body string) *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/v1/files/home", bytes.NewBufferString(body)))
		return rec
	}

	for _, c := range []struct {
		body string
		want int
	}{
		{`{"name":"l","type":"symlink"}`, http.StatusBadRequest},
		{`{"name":"l","type":"file","target":"home/photos"}`, http.StatusBadRequest},
		{`{"name":"l","type":"directory","target":"home/photos"}`, http.StatusBadRequest},
		{`{"name":"l","type":"symlink","target":"other/b.txt"}`, http.StatusBadRequest},
		{`{"name":"l","type":"symlink","target":"home/escape"}`, http.StatusForbidden},
	} {
		if rec := post(c.body); rec.Code != c.want {
			t.Errorf("POST %s: status = %d, want %d: %s", c.body, rec.Code, c.want, rec.Body.String())
		}
	}
	if _, err := os.Lstat(filepath.Join(home, "l")); !os.IsNotExist(err) {
		t.Fatalf("a refused request made an entry: %v", err)
	}

	rec := post(`{"name":"Link to photos","type":"symlink","target":"home/photos"}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("create link: status = %d: %s", rec.Code, rec.Body.String())
	}
	var created map[string]json.RawMessage
	if err := json.Unmarshal(rec.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	if string(created["isDir"]) != "false" || string(created["link"]) != `{"isDir":true}` {
		t.Fatalf("created link = %s, want the link itself with link.isDir", rec.Body.String())
	}

	rec = httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/v1/files/list/home", nil))
	var listing struct {
		Items []map[string]json.RawMessage `json:"items"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &listing); err != nil {
		t.Fatal(err)
	}
	want := map[string][2]string{
		`"photos"`:         {"true", ""},
		`"Link to photos"`: {"false", `{"isDir":true}`},
		// It leaves the mount, so the listing does not say what it points to.
		`"escape"`: {"false", ""},
	}
	for _, item := range listing.Items {
		expected := want[string(item["name"])]
		if got := [2]string{string(item["isDir"]), string(item["link"])}; got != expected {
			t.Errorf("listed %s: isDir, link = %v, want %v", item["name"], got, expected)
		}
	}
	if len(listing.Items) != len(want) {
		t.Fatalf("listing = %s", rec.Body.String())
	}
}
