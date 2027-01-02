package service

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

type heardChanges struct {
	mu      sync.Mutex
	changed []string
}

func (h *heardChanges) Changed(paths ...string) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.changed = append(h.changed, paths...)
}
func (h *heardChanges) Moved(from, to string) { h.Changed(from, to) }
func (h *heardChanges) MovedBatch(moves []catalog.PathMove) {
	for _, m := range moves {
		h.Changed(m.From, m.To)
	}
}
func (h *heardChanges) Listed(string) {}

func (h *heardChanges) heard(p string) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return slices.Contains(h.changed, p)
}

// Writes that go around FileService still reach the catalog, so folders
// checked on a timer show them at once.
func TestUploadsShareLinksAndTrashTellTheCatalog(t *testing.T) {
	t.Run("upload", func(t *testing.T) {
		fsys := filesystem.NewMemMapFS()
		if err := fsys.MkdirAll("/data/media", 0o755); err != nil {
			t.Fatal(err)
		}
		heard := &heardChanges{}
		files := WithFileChanges(NewFileService(fsys, FileServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: "/data/media"}}}), heard)
		content := []byte("photo")
		digest := sha256.Sum256(content)
		_, err := NewUploadService(files, t.TempDir()).AcceptChunk(context.Background(), "mira", "media/beach.jpg", UploadChunk{
			UploadID: "one", ChunkIndex: 0, TotalChunks: 1, ChunkSize: 8, TotalSize: int64(len(content)),
			Checksum: "sha256:" + hex.EncodeToString(digest[:]),
		}, bytes.NewReader(content))
		if err != nil || !heard.heard("media/beach.jpg") {
			t.Fatalf("upload: %v, heard %v", err, heard.changed)
		}
	})

	t.Run("share link", func(t *testing.T) {
		fsys := filesystem.NewMemMapFS()
		setupShareTestFS(fsys)
		data := []byte(`{"shares":[{"id":"drop","token":"drop-token","mountName":"media","relPath":"subdir","isFolder":true,"permissions":{"upload":true,"delete":true,"manage":true},"fileName":"subdir","createdAt":"2025-01-01T00:00:00Z","createdBy":"owner"}]}`)
		if err := fsys.WriteFile(filepath.Join("/data", config.SharesFileName), data, 0o600); err != nil {
			t.Fatal(err)
		}
		heard := &heardChanges{}
		shares := NewShareService(fsys, ShareServiceConfig{DataDir: "/data", MaxUploadBytes: 64, Mounts: shareTestMounts, Changes: heard})
		ctx := context.Background()
		if _, _, err := shares.WriteForRecipientPath(ctx, "drop-token", "notes.txt", strings.NewReader("hello")); err != nil {
			t.Fatal(err)
		}
		if err := shares.CreateFolderForRecipient(ctx, "drop-token", "trip"); err != nil {
			t.Fatal(err)
		}
		if err := shares.DeleteForRecipientPath(ctx, "drop-token", "notes.txt"); err != nil {
			t.Fatal(err)
		}
		for _, p := range []string{"media/subdir/notes.txt", "media/subdir/trip"} {
			if !heard.heard(p) {
				t.Errorf("%s was not reported: %v", p, heard.changed)
			}
		}
	})

	t.Run("trash", func(t *testing.T) {
		_, _, _, _, _, _, _, trash := setupV07Fixture(t, []string{"mira"}, nil)
		heard := &heardChanges{}
		trash.SetChanges(heard)
		ctx := authcontext.WithUsername(context.Background(), "mira")
		moved, err := trash.MoveToTrash(ctx, "mira", []string{"Media/Photos/beach.jpg"})
		if err != nil || len(moved.Items) != 1 || !heard.heard("Media/Photos/beach.jpg") {
			t.Fatalf("move to Trash: %+v %v, heard %v", moved, err, heard.changed)
		}
		heard.changed = nil
		if _, err := trash.Restore(ctx, "mira", moved.Items[0].ID, ""); err != nil || !heard.heard("Media/Photos/beach.jpg") {
			t.Fatalf("restore: %v, heard %v", err, heard.changed)
		}
	})
}
