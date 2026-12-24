package service

import (
	"bytes"
	"context"
	"errors"
	"maps"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"sync"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func hiddenFixture(t *testing.T, files ...string) (FileService, string) {
	t.Helper()
	home := t.TempDir()
	for _, name := range files {
		path := filepath.Join(home, name)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "home", Path: home}}}), home
}

func hiddenNames(t *testing.T, svc FileService, folder string) []string {
	t.Helper()
	list, err := svc.List(context.Background(), folder)
	if err != nil {
		t.Fatal(err)
	}
	var hidden []string
	for _, item := range list.Items {
		if item.Hidden {
			hidden = append(hidden, item.Name)
		}
	}
	slices.Sort(hidden)
	return hidden
}

func TestSetHiddenListsTheItemInItsFolderAndTakesItBack(t *testing.T) {
	svc, home := hiddenFixture(t, "docs/a.txt", "docs/b.txt", "docs/.profile")
	ctx := context.Background()
	list := filepath.Join(home, "docs", ".hidden")
	// Another file manager's names, with Windows line ends and a blank line, are kept.
	if err := os.WriteFile(list, []byte("kept\r\n\nb.txt\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := hiddenNames(t, svc, "home/docs"); !slices.Equal(got, []string{"b.txt"}) {
		t.Fatalf("listed before = %v", got)
	}

	item, err := svc.SetHidden(ctx, "home/docs/a.txt", true)
	if err != nil || !item.Hidden || item.Path != "home/docs/a.txt" {
		t.Fatalf("hide = %+v, %v", item, err)
	}
	if content, _ := os.ReadFile(list); string(content) != "kept\nb.txt\na.txt\n" {
		t.Fatalf(".hidden = %q", content)
	}
	if info, err := os.Stat(list); err != nil || info.Mode().Perm() != 0o600 {
		t.Fatalf("rewritten .hidden mode = %v, %v", info, err)
	}
	// Hiding again, or hiding a dot name, which is hidden already, writes nothing.
	for _, path := range []string{"home/docs/a.txt", "home/docs/.profile"} {
		if _, err := svc.SetHidden(ctx, path, true); err != nil {
			t.Fatal(err)
		}
	}
	if content, _ := os.ReadFile(list); string(content) != "kept\nb.txt\na.txt\n" {
		t.Fatalf(".hidden after no-ops = %q", content)
	}
	if got := hiddenNames(t, svc, "home/docs"); !slices.Equal(got, []string{"a.txt", "b.txt"}) {
		t.Fatalf("listed after hide = %v", got)
	}

	for _, name := range []string{"a.txt", "b.txt"} {
		if item, err := svc.SetHidden(ctx, "home/docs/"+name, false); err != nil || item.Hidden {
			t.Fatalf("unhide %s = %+v, %v", name, item, err)
		}
	}
	if content, _ := os.ReadFile(list); string(content) != "kept\n" {
		t.Fatalf(".hidden after unhide = %q", content)
	}
	if _, err := svc.SetHidden(ctx, "home/docs/kept", false); !errors.Is(err, ErrPathNotFound) {
		t.Fatalf("unhide a missing item = %v, want ErrPathNotFound", err)
	}
	// The last name gone, the file goes too.
	if err := os.WriteFile(filepath.Join(home, "docs", "kept"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.SetHidden(ctx, "home/docs/kept", false); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Lstat(list); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("an emptied .hidden is left: %v", err)
	}
	if got := hiddenNames(t, svc, "home/docs"); len(got) != 0 {
		t.Fatalf("listed after the file went = %v", got)
	}
}

func TestSetHiddenRefusesWhatCannotBeListed(t *testing.T) {
	svc, home := hiddenFixture(t, "a.txt", "docs/b.txt")
	ctx := context.Background()
	if _, err := svc.SetHidden(ctx, "home", true); !errors.Is(err, ErrInvalidOperation) {
		t.Fatalf("hide the mount root = %v, want ErrInvalidOperation", err)
	}
	// A mount of / is its own parent, so its root would otherwise be listed in /.hidden.
	system := NewFileService(filesystem.NewMemMapFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "system", Path: "/"}}})
	if _, err := system.SetHidden(ctx, "system", true); !errors.Is(err, ErrInvalidOperation) {
		t.Fatalf("hide a mount of / = %v, want ErrInvalidOperation", err)
	}

	readOnly := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "home", Path: home, ReadOnly: true}}})
	if _, err := readOnly.SetHidden(ctx, "home/a.txt", true); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("hide on a read-only mount = %v, want ErrPermissionDenied", err)
	}

	// Windows allows neither a carriage return in a name nor a link without privileges.
	if runtime.GOOS == "windows" {
		return
	}
	if err := os.WriteFile(filepath.Join(home, "line\r"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.SetHidden(ctx, "home/line\r", true); !errors.Is(err, ErrUnlistableName) {
		t.Fatalf("hide a name ending in CR = %v, want ErrUnlistableName", err)
	}
	// A link at .hidden would have the server read, or replace, another file.
	secret := filepath.Join(t.TempDir(), "secret")
	if err := os.WriteFile(secret, []byte("b.txt\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(secret, filepath.Join(home, "docs", ".hidden")); err != nil {
		t.Fatal(err)
	}
	if got := hiddenNames(t, svc, "home/docs"); len(got) != 0 {
		t.Fatalf("a linked .hidden hid %v", got)
	}
	if _, err := svc.SetHidden(ctx, "home/docs/b.txt", false); !errors.Is(err, filesystem.ErrHiddenListUnusable) {
		t.Fatalf("edit a linked .hidden = %v, want ErrHiddenListUnusable", err)
	}
	if content, _ := os.ReadFile(secret); string(content) != "b.txt\n" {
		t.Fatalf("the link's target changed to %q", content)
	}
}

func TestPeekAndSearchHonourTheHiddenList(t *testing.T) {
	svc := peekService(t, "a.png", "b.png", "c.txt", "d.txt", ".hidden")
	ctx := context.Background()
	fsys := svc.GetFilesystem()
	if err := fsys.WriteFile("/data/media/folder/.hidden", []byte("a.png\nc.txt\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	items, err := svc.Peek(ctx, "media/folder", false)
	if err != nil {
		t.Fatal(err)
	}
	if want := []string{"b.png", "d.txt"}; !slices.Equal(names(items), want) {
		t.Fatalf("peek = %v, want %v", names(items), want)
	}
	if items, err = svc.Peek(ctx, "media/folder", true); err != nil || !slices.Equal(names(items), []string{"a.png", "b.png", ".hidden"}) {
		t.Fatalf("peek with hidden = %v, %v", names(items), err)
	}

	search := NewSearchService(fsys, SearchServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: "/data/media"}}})
	results, err := search.Search(ctx, "media", ".")
	if err != nil {
		t.Fatal(err)
	}
	var hidden []string
	for _, result := range results {
		if result.Hidden {
			hidden = append(hidden, result.Name)
		}
	}
	slices.Sort(hidden)
	if want := []string{"a.png", "c.txt"}; !slices.Equal(hidden, want) {
		t.Fatalf("hidden search results = %v, want %v", hidden, want)
	}
}

func TestSearchMarksWhatHiddenFoldersHold(t *testing.T) {
	fsys := filesystem.NewMemMapFS()
	for _, file := range []string{"/data/media/private/deep/report.txt", "/data/media/.cache/report.txt", "/data/media/docs/report.txt"} {
		if err := fsys.MkdirAll(filepath.Dir(file), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := fsys.WriteFile(file, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := fsys.WriteFile("/data/media/.hidden", []byte("private\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	search := NewSearchService(fsys, SearchServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: "/data/media"}}})
	inside := func(path string) map[string]bool {
		t.Helper()
		results, err := search.Search(context.Background(), path, "report")
		if err != nil {
			t.Fatal(err)
		}
		marks := make(map[string]bool, len(results))
		for _, result := range results {
			marks[result.Path] = result.InsideHidden
		}
		return marks
	}
	want := map[string]bool{"media/private/deep/report.txt": true, "media/.cache/report.txt": true, "media/docs/report.txt": false}
	if got := inside("media"); !maps.Equal(got, want) {
		t.Fatalf("inside hidden = %v, want %v", got, want)
	}
	// Searched from inside the hidden folder, nothing below it is hidden.
	if got := inside("media/private"); !maps.Equal(got, map[string]bool{"media/private/deep/report.txt": false}) {
		t.Fatalf("searched inside the hidden folder = %v", got)
	}
}

func TestHiddenListLocksHoldOnlyTheirFolder(t *testing.T) {
	releaseA := hiddenLists.lock("/data/a")
	otherFolder := make(chan struct{})
	go func() {
		defer close(otherFolder)
		hiddenLists.lock("/data/b")()
	}()
	select {
	case <-otherFolder:
	case <-time.After(5 * time.Second):
		t.Fatal("an edit of another folder waited for /data/a")
	}

	var wg sync.WaitGroup
	sameFolder := make(chan struct{})
	wg.Add(1)
	go func() {
		defer wg.Done()
		release := hiddenLists.lock("/data/a")
		close(sameFolder)
		release()
	}()
	select {
	case <-sameFolder:
		t.Fatal("a second edit of /data/a did not wait")
	case <-time.After(50 * time.Millisecond):
	}
	releaseA()
	wg.Wait()
	hiddenLists.mu.Lock()
	left := len(hiddenLists.held)
	hiddenLists.mu.Unlock()
	if left != 0 {
		t.Fatalf("%d folder locks kept after their last user", left)
	}
}

func TestSetHiddenKeepsSharedModeAndRefusesOversizedEdit(t *testing.T) {
	svc, home := hiddenFixture(t, "a", "b")
	path := filepath.Join(home, ".hidden")
	data := bytes.Repeat([]byte("x"), filesystem.MaxHiddenListBytes-3)
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(path, 0o664); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.SetHidden(t.Context(), "home/a", true); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.SetHidden(t.Context(), "home/b", true); !errors.Is(err, filesystem.ErrHiddenListUnusable) {
		t.Fatalf("oversized edit: %v", err)
	}
	if got, err := os.ReadFile(path); err != nil || !bytes.Equal(got, append(data, '\n', 'a', '\n')) {
		t.Fatalf("last valid list changed: %d bytes, %v", len(got), err)
	}
	if info, err := os.Stat(path); err != nil || runtime.GOOS != "windows" && info.Mode().Perm() != 0o664 {
		t.Fatalf("shared mode lost: %v, %v", info, err)
	}
}
