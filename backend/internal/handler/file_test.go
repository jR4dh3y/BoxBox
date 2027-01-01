package handler

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io/fs"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"syscall"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

func setupTestFileHandler() (*FileHandler, *filesystem.AferoFS) {
	fs := filesystem.NewMemMapFS()
	_ = fs.MkdirAll("/data/media", 0755)
	_ = fs.MkdirAll("/data/documents", 0755)

	mounts := []model.MountPoint{
		{Name: "media", Path: "/data/media", ReadOnly: false},
		{Name: "documents", Path: "/data/documents", ReadOnly: false},
	}

	fileSvc := service.NewFileService(fs, service.FileServiceConfig{MountPoints: mounts})
	return NewFileHandler(fileSvc), fs
}

func createFileTestRouter(handler *FileHandler) *chi.Mux {
	r := chi.NewRouter()
	r.Route("/api/v1/files", func(r chi.Router) {
		handler.RegisterRoutes(r)
	})
	return r
}

func TestDirectoryListingEndpointsReturnCompleteRefreshableResults(t *testing.T) {
	handler, fs := setupTestFileHandler()
	router := createFileTestRouter(handler)
	dir := "/data/media/listing"
	if err := fs.MkdirAll(dir, 0755); err != nil {
		t.Fatal(err)
	}
	for i := range 75 {
		name := fmt.Sprintf("file%03d.txt", i)
		if err := fs.WriteFile(dir+"/"+name, nil, 0644); err != nil {
			t.Fatal(err)
		}
	}

	endpoints := []string{
		"/api/v1/files/list/media/listing",
		"/api/v1/files/media/listing",
	}
	getListing := func(endpoint string) model.FileList {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, endpoint, nil))
		if rec.Code != http.StatusOK {
			t.Fatalf("GET %s returned %d: %s", endpoint, rec.Code, rec.Body.String())
		}

		var fields map[string]json.RawMessage
		if err := json.Unmarshal(rec.Body.Bytes(), &fields); err != nil {
			t.Fatal(err)
		}
		if len(fields) != 2 || fields["path"] == nil || fields["items"] == nil {
			t.Fatalf("listing response fields = %v, want only path and items", fields)
		}

		var listing model.FileList
		if err := json.Unmarshal(rec.Body.Bytes(), &listing); err != nil {
			t.Fatal(err)
		}
		for i := range listing.Items {
			if endpoint == "/api/v1/files/media/listing" && listing.Items[i].Path == "" {
				t.Fatal("file-info directory response lost its entry paths")
			}
			if listing.Items[i].Path == "" {
				listing.Items[i].Path = listing.Path + "/" + listing.Items[i].Name
			}
		}
		return listing
	}

	for _, endpoint := range endpoints {
		listing := getListing(endpoint)
		if listing.Path != "media/listing" || len(listing.Items) != 75 {
			t.Fatalf("initial listing = path %q, %d items; want media/listing and 75", listing.Path, len(listing.Items))
		}
		// The server sends directory order; the client sorts.
		for i, name := range sortedNames(listing) {
			if want := fmt.Sprintf("file%03d.txt", i); name != want {
				t.Fatalf("initial item %d = %q, want %q", i, name, want)
			}
		}
	}

	if err := fs.WriteFile(dir+"/file075.txt", nil, 0644); err != nil {
		t.Fatal(err)
	}
	for _, endpoint := range endpoints {
		listing := getListing(endpoint)
		if listing.Path != "media/listing" || len(listing.Items) != 76 {
			t.Fatalf("refreshed listing = path %q, %d items; want media/listing and 76", listing.Path, len(listing.Items))
		}
		names := sortedNames(listing)
		if got := names[len(names)-1]; got != "file075.txt" {
			t.Fatalf("refreshed final item = %q, want file075.txt", got)
		}
	}
}

func sortedNames(listing model.FileList) []string {
	names := make([]string, 0, len(listing.Items))
	for _, item := range listing.Items {
		names = append(names, item.Name)
	}
	slices.Sort(names)
	return names
}

func TestCreateItemRejectsExistingFileViaAPI(t *testing.T) {
	handler, fs := setupTestFileHandler()
	router := createFileTestRouter(handler)

	if err := fs.WriteFile("/data/media/note.txt", []byte("existing"), 0644); err != nil {
		t.Fatal(err)
	}

	req := httptest.NewRequest(
		http.MethodPost,
		"/api/v1/files/media",
		bytes.NewBufferString(`{"name":"note.txt","type":"file"}`),
	)
	rec := httptest.NewRecorder()

	router.ServeHTTP(rec, req)

	if rec.Code != http.StatusConflict {
		t.Fatalf("expected status %d, got %d: %s", http.StatusConflict, rec.Code, rec.Body.String())
	}
}

func TestDeleteSymlinkToFolderNeedsNoConfirmationAndKeepsTarget(t *testing.T) {
	home := t.TempDir()
	photos := filepath.Join(home, "photos")
	if err := os.MkdirAll(photos, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(photos, "a.jpg"), []byte("jpeg"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(photos, filepath.Join(home, "shortcut")); err != nil {
		t.Fatal(err)
	}
	fileSvc := service.NewFileService(filesystem.NewOsFS(), service.FileServiceConfig{
		MountPoints: []model.MountPoint{{Name: "home", Path: home}},
	})
	router := createFileTestRouter(NewFileHandler(fileSvc))

	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodDelete, "/api/v1/files/home/photos", nil))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("unconfirmed folder delete: status = %d, want %d", rec.Code, http.StatusBadRequest)
	}

	rec = httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodDelete, "/api/v1/files/home/shortcut", nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("symlink delete: status = %d, body = %s", rec.Code, rec.Body.String())
	}
	if _, err := os.Lstat(filepath.Join(home, "shortcut")); !os.IsNotExist(err) {
		t.Fatalf("symlink still exists: %v", err)
	}
	if _, err := os.Stat(filepath.Join(photos, "a.jpg")); err != nil {
		t.Fatalf("symlink target was deleted: %v", err)
	}
}

func TestRemoveEmptyDirectoryOnlyRemovesEmptyFolders(t *testing.T) {
	home := t.TempDir()
	for _, name := range []string{"empty", "full"} {
		if err := os.Mkdir(filepath.Join(home, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(home, "full", "new.txt"), []byte("keep"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("empty", filepath.Join(home, "link")); err != nil {
		t.Fatal(err)
	}
	files := service.NewFileService(filesystem.NewOsFS(), service.FileServiceConfig{
		MountPoints: []model.MountPoint{{Name: "home", Path: home}},
	})
	router := chi.NewRouter()
	router.Route("/api/v1/empty-directories", NewFileHandler(files).RegisterEmptyDirectoryRoutes)

	for _, tc := range []struct {
		path   string
		status int
	}{
		{"full", http.StatusConflict},
		{"full/new.txt", http.StatusBadRequest},
		{"link", http.StatusBadRequest},
		{"empty", http.StatusNoContent},
	} {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodDelete, "/api/v1/empty-directories/home/"+tc.path, nil))
		if rec.Code != tc.status {
			t.Fatalf("%s: got %d, want %d: %s", tc.path, rec.Code, tc.status, rec.Body.String())
		}
	}
	if _, err := os.Lstat(filepath.Join(home, "link")); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(home, "full", "new.txt")); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(home, "empty")); !os.IsNotExist(err) {
		t.Fatalf("empty directory remains: %v", err)
	}
}

// refusingModeService answers every mode change with err.
type refusingModeService struct {
	service.FileManager
	err error
}

func (s refusingModeService) SetMode(context.Context, string, fs.FileMode) (fs.FileMode, error) {
	return 0, s.err
}

func TestPatchChangesTheModeOrSavesContent(t *testing.T) {
	if runtime.GOOS != "linux" {
		t.Skip("permission changes are offered on Linux only")
	}
	home := t.TempDir()
	notes := filepath.Join(home, "notes.txt")
	if err := os.WriteFile(notes, []byte("old"), 0o600); err != nil {
		t.Fatal(err)
	}
	fileSvc := service.NewFileService(filesystem.NewOsFS(), service.FileServiceConfig{
		MountPoints: []model.MountPoint{{Name: "home", Path: home}},
	})
	router := createFileTestRouter(NewFileHandler(fileSvc))
	patch := func(router http.Handler, body string) *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodPatch, "/api/v1/files/home/notes.txt", strings.NewReader(body)))
		return rec
	}

	if rec := patch(router, `{"mode":420}`); rec.Code != http.StatusOK || strings.TrimSpace(rec.Body.String()) != `{"mode":420}` {
		t.Fatalf("mode change: %d %s", rec.Code, rec.Body.String())
	}
	if info, err := os.Stat(notes); err != nil || info.Mode().Perm() != 0o644 {
		t.Fatalf("mode on disk = %v, %v", info.Mode(), err)
	}
	if rec := patch(router, `{"content":"new"}`); rec.Code != http.StatusOK {
		t.Fatalf("save: %d %s", rec.Code, rec.Body.String())
	}
	// A body must hold exactly one of content, mode and hidden: none of these may empty the file.
	for _, body := range []string{`{}`, `{"mode":null}`, `{"content":null}`, `{"content":"","mode":null}`, `{"mode":0,"content":null}`, `{"mode":420,"content":"x"}`, `{"mode":512}`, `{"mode":-1}`, `{"hidden":null}`, `{"hidden":"yes"}`, `{"hidden":true,"content":""}`, `{"hidden":false,"mode":420}`} {
		rec := patch(router, body)
		var response model.ErrorResponse
		if err := json.Unmarshal(rec.Body.Bytes(), &response); err != nil || rec.Code != http.StatusBadRequest || response.Code != model.ErrCodeValidationError {
			t.Errorf("%s: %d %s, want 400 VALIDATION_ERROR", body, rec.Code, rec.Body.String())
		}
	}
	if content, err := os.ReadFile(notes); err != nil || string(content) != "new" {
		t.Fatalf("saved content = %q, %v", content, err)
	}
	if info, err := os.Stat(notes); err != nil || info.Mode().Perm() != 0o644 {
		t.Fatalf("a refused body changed the mode to %v, %v", info.Mode(), err)
	}
	if rec := patch(router, `{"hidden":true}`); rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), `"hidden":true`) {
		t.Fatalf("hide: %d %s", rec.Code, rec.Body.String())
	}
	if content, err := os.ReadFile(filepath.Join(home, ".hidden")); err != nil || string(content) != "notes.txt\n" {
		t.Fatalf(".hidden = %q, %v", content, err)
	}
	if rec := patch(router, `{"hidden":false}`); rec.Code != http.StatusOK || strings.Contains(rec.Body.String(), `"hidden"`) {
		t.Fatalf("unhide: %d %s", rec.Code, rec.Body.String())
	}

	for _, refusal := range []struct {
		err    error
		status int
		code   string
	}{
		{fmt.Errorf("%w: %w", service.ErrModeRefused, syscall.EPERM), http.StatusForbidden, model.ErrCodePermissionDenied},
		{fmt.Errorf("%w: %w", service.ErrReadOnlyFilesystem, syscall.EROFS), http.StatusForbidden, model.ErrCodeReadOnly},
		{service.ErrModeUnsupported, http.StatusNotImplemented, model.ErrCodeValidationError},
		{service.ErrNotInItemGroup, http.StatusForbidden, model.ErrCodePermissionDenied},
		{service.ErrSharedGroupCleared, http.StatusForbidden, model.ErrCodePermissionDenied},
	} {
		rec := patch(createFileTestRouter(NewFileHandler(refusingModeService{fileSvc, refusal.err})), `{"mode":420}`)
		var response model.ErrorResponse
		if err := json.Unmarshal(rec.Body.Bytes(), &response); err != nil || rec.Code != refusal.status || response.Code != refusal.code {
			t.Errorf("%v: %d %s, want %d %s", refusal.err, rec.Code, rec.Body.String(), refusal.status, refusal.code)
		}
	}
}
