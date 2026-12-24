package service

import (
	"context"
	"errors"
	"fmt"
	iofs "io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func newTestRecentFiles(t *testing.T) (*RecentFiles, *RecentStore, filesystem.FS) {
	t.Helper()
	fs := filesystem.NewMemMapFS()
	for _, dir := range []string{"/srv/media/docs", "/srv/other", "/data"} {
		if err := fs.MkdirAll(dir, 0755); err != nil {
			t.Fatal(err)
		}
	}
	store := NewRecentStore(fs, "/data")
	tick := time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)
	store.now = func() time.Time { tick = tick.Add(time.Second); return tick }
	mounts := []model.MountPoint{{Name: "media", Path: "/srv/media"}}
	return NewRecentFiles(store, fs, mounts), store, fs
}

func recentPaths(t *testing.T, recent *RecentFiles, username string) []string {
	t.Helper()
	files, err := recent.List(context.Background(), username)
	if err != nil {
		t.Fatalf("List(%s): %v", username, err)
	}
	paths := make([]string, len(files))
	for i, file := range files {
		paths[i] = file.Path
	}
	return paths
}

func TestRecentFilesKeepEachAccountsNewestExistingFiles(t *testing.T) {
	recent, store, fs := newTestRecentFiles(t)
	ctx := context.Background()
	for _, name := range []string{"a.txt", "b.txt", "c.txt"} {
		if err := fs.WriteFile("/srv/media/docs/"+name, []byte(name), 0644); err != nil {
			t.Fatal(err)
		}
	}

	// A batch records in order; a second use moves a file to the front instead of repeating it.
	if err := recent.Record(ctx, "alice", []string{"media/docs/a.txt", "media/docs/b.txt"}); err != nil {
		t.Fatal(err)
	}
	if err := recent.Record(ctx, "alice", []string{"/media/docs/./a.txt", "media/docs"}); err != nil {
		t.Fatal(err)
	}
	if err := recent.Record(ctx, "bob", []string{"media/docs/c.txt"}); err != nil {
		t.Fatal(err)
	}
	if got, want := recentPaths(t, recent, "alice"), []string{"media/docs/a.txt", "media/docs/b.txt"}; !slices.Equal(got, want) {
		t.Fatalf("alice = %v, want %v (folders are skipped, newest first)", got, want)
	}
	if got, want := recentPaths(t, recent, "bob"), []string{"media/docs/c.txt"}; !slices.Equal(got, want) {
		t.Fatalf("bob = %v, want %v", got, want)
	}
	if err := fs.WriteFile("/srv/media/docs/.hidden", []byte("b.txt\n"), 0644); err != nil {
		t.Fatal(err)
	}
	files, _ := recent.List(ctx, "alice")
	if len(files) != 2 || files[0].Hidden || !files[1].Hidden {
		t.Fatalf("recent files should stay visible with the current hidden marks: %+v", files)
	}
	if files[0].Name != "a.txt" || files[0].IsDir || files[0].Size != 5 || !files[0].UsedAt.After(files[1].UsedAt) {
		t.Fatalf("entry = %+v, want a.txt described and used after b.txt", files[0])
	}

	// Paths outside the mounts, or missing, are refused without recording anything.
	for _, path := range []string{"other/x.txt", "media/../other", "media/docs/missing.txt"} {
		if err := recent.Record(ctx, "alice", []string{"media/docs/c.txt", path}); err == nil {
			t.Fatalf("Record(%q) succeeded", path)
		}
	}
	if err := recent.Record(ctx, "alice", nil); !errors.Is(err, ErrInvalidRecentFiles) {
		t.Fatalf("empty Record = %v, want ErrInvalidRecentFiles", err)
	}
	if got := recentPaths(t, recent, "alice"); len(got) != 2 {
		t.Fatalf("refused records changed the list: %v", got)
	}

	// The in-memory filesystem reports no device, so a file that is gone could
	// be on a drive that is away: it drops out of the response but stays stored.
	if err := fs.Remove("/srv/media/docs/b.txt"); err != nil {
		t.Fatal(err)
	}
	if got, want := recentPaths(t, recent, "alice"), []string{"media/docs/a.txt"}; !slices.Equal(got, want) {
		t.Fatalf("after delete = %v, want %v", got, want)
	}
	stored, err := store.list("alice")
	if err != nil || len(stored) != 2 {
		t.Fatalf("stored after delete = %v, %v; want the entry kept without a device", stored, err)
	}

	if err := recent.Clear("alice"); err != nil {
		t.Fatal(err)
	}
	if got := recentPaths(t, recent, "alice"); len(got) != 0 {
		t.Fatalf("after Clear = %v", got)
	}
	if got := recentPaths(t, recent, "bob"); len(got) != 1 {
		t.Fatalf("Clear for alice changed bob's list: %v", got)
	}
}

func TestRecentFilesKeepTheNewestUpToTheLimit(t *testing.T) {
	recent, _, fs := newTestRecentFiles(t)
	paths := make([]string, config.RecentFilesLimit+5)
	for i := range paths {
		name := fmt.Sprintf("f%03d.txt", i)
		if err := fs.WriteFile("/srv/media/"+name, nil, 0644); err != nil {
			t.Fatal(err)
		}
		paths[i] = "media/" + name
	}
	if err := recent.Record(context.Background(), "alice", paths[:config.RecentFilesLimit]); err != nil {
		t.Fatal(err)
	}
	if err := recent.Record(context.Background(), "alice", paths[config.RecentFilesLimit:]); err != nil {
		t.Fatal(err)
	}
	got := recentPaths(t, recent, "alice")
	if len(got) != config.RecentFilesLimit || got[0] != paths[len(paths)-1] || got[len(got)-1] != paths[5] {
		t.Fatalf("got %d entries from %s to %s, want %d from %s to %s", len(got), got[0], got[len(got)-1],
			config.RecentFilesLimit, paths[len(paths)-1], paths[5])
	}
	if err := recent.Record(context.Background(), "alice", paths); !errors.Is(err, ErrInvalidRecentFiles) {
		t.Fatalf("Record of %d paths = %v, want ErrInvalidRecentFiles", len(paths), err)
	}
}

func TestRecentStorePrunesRemovedAccounts(t *testing.T) {
	recent, store, fs := newTestRecentFiles(t)
	if err := fs.WriteFile("/srv/media/a.txt", nil, 0644); err != nil {
		t.Fatal(err)
	}
	for _, username := range []string{"alice", "gone"} {
		if err := recent.Record(context.Background(), username, []string{"media/a.txt"}); err != nil {
			t.Fatal(err)
		}
	}
	if err := fs.WriteFile("/data/recent/notes.txt", nil, 0644); err != nil {
		t.Fatal(err)
	}
	if err := store.Prune(func(username string) bool { return username != "alice" }); err != nil {
		t.Fatal(err)
	}
	if got := recentPaths(t, recent, "alice"); len(got) != 1 {
		t.Fatalf("alice lost her list: %v", got)
	}
	if got := recentPaths(t, recent, "gone"); len(got) != 0 {
		t.Fatalf("removed account kept %v", got)
	}
	if exists, _ := fs.Exists("/data/recent/notes.txt"); !exists {
		t.Fatal("Prune removed a file that is not a recent list")
	}
}

// driveFS reports the files under drive on a device of their own while mounted,
// as a separately mounted drive does.
type driveFS struct {
	filesystem.FS
	drive   string
	mounted bool
}

type driveInfo struct{ iofs.FileInfo }

func (driveInfo) Sys() any {
	return filesystem.WorkerSys{ID: filesystem.FileID{Device: 4242, Inode: 1}}
}

func (d *driveFS) Stat(name string) (iofs.FileInfo, error) {
	info, err := d.FS.Stat(name)
	if err == nil && d.mounted && (name == d.drive || strings.HasPrefix(name, d.drive+string(filepath.Separator))) {
		return driveInfo{info}, nil
	}
	return info, err
}

func TestRecentFilesHideEntriesOfAMissingMountWithoutForgettingThem(t *testing.T) {
	// The OS filesystem, since an in-memory one resolves a missing mount root without an error.
	root, err := filepath.EvalSymlinks(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	media, usb := filepath.Join(root, "media"), filepath.Join(root, "usb")
	fs := &driveFS{FS: filesystem.NewOsFS(), drive: usb, mounted: true}
	write := func(paths ...string) {
		t.Helper()
		for _, path := range paths {
			if err := fs.MkdirAll(filepath.Dir(path), 0755); err != nil {
				t.Fatal(err)
			}
			if err := fs.WriteFile(path, nil, 0644); err != nil {
				t.Fatal(err)
			}
		}
	}
	write(filepath.Join(media, "a.txt"), filepath.Join(usb, "b.txt"), filepath.Join(usb, "docs", "c.txt"))
	store := NewRecentStore(fs, filepath.Join(root, "data"))
	both := []model.MountPoint{{Name: "media", Path: media}, {Name: "usb", Path: usb}}
	if err := NewRecentFiles(store, fs, both).Record(context.Background(), "alice", []string{"usb/b.txt", "usb/docs/c.txt", "media/a.txt"}); err != nil {
		t.Fatal(err)
	}
	listed := func(mounts []model.MountPoint, want []string, stored int, when string) {
		t.Helper()
		if got := recentPaths(t, NewRecentFiles(store, fs, mounts), "alice"); !slices.Equal(got, want) {
			t.Fatalf("%s: listed %v, want %v", when, got, want)
		}
		if records, err := store.list("alice"); err != nil || len(records) != stored {
			t.Fatalf("%s: stored %v, %v; want %d entries", when, records, err, stored)
		}
	}

	listed(both[:1], []string{"media/a.txt"}, 3, "left out of the mounts, as when discovery misses a drive")
	fs.mounted = false
	if err := fs.RemoveAll(usb); err != nil {
		t.Fatal(err)
	}
	listed(both, []string{"media/a.txt"}, 3, "configured, but its folder is gone with the drive")
	// The mount point stays behind, and something wrote into it while the drive was away.
	write(filepath.Join(usb, "stray.txt"))
	listed(both, []string{"media/a.txt"}, 3, "unmounted with a stray file in its mount point")

	fs.mounted = true
	write(filepath.Join(usb, "b.txt"), filepath.Join(usb, "docs", "c.txt"))
	listed(both, []string{"media/a.txt", "usb/docs/c.txt", "usb/b.txt"}, 3, "with the drive back")
	// Deleted from the mounted drive, folder and all: forgotten.
	if err := fs.RemoveAll(filepath.Join(usb, "docs")); err != nil {
		t.Fatal(err)
	}
	listed(both, []string{"media/a.txt", "usb/b.txt"}, 2, "after a delete on the drive")

	// An entry recorded where no device was known is kept even where one is known now.
	if err := store.add("alice", []recentRecord{{Path: "media/a.txt"}}); err != nil {
		t.Fatal(err)
	}
	if err := fs.Remove(filepath.Join(media, "a.txt")); err != nil {
		t.Fatal(err)
	}
	listed(both, []string{"usb/b.txt"}, 2, "after a delete of a file recorded without a device")
}

func TestRecentFilesSkipFilesTheAccountCannotRead(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root reads a file without read permission")
	}
	fs := filesystem.NewOsFS()
	root := t.TempDir()
	locked, open := filepath.Join(root, "locked.txt"), filepath.Join(root, "open.txt")
	for _, path := range []string{locked, open} {
		if err := fs.WriteFile(path, nil, 0644); err != nil {
			t.Fatal(err)
		}
	}
	store := NewRecentStore(fs, t.TempDir())
	recent := NewRecentFiles(store, fs, []model.MountPoint{{Name: "media", Path: root}})
	if err := recent.Record(context.Background(), "alice", []string{"media/locked.txt", "media/open.txt"}); err != nil {
		t.Fatal(err)
	}
	if err := fs.Chmod(locked, 0); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = fs.Chmod(locked, 0644) })

	// Listed: hidden while unreadable, but kept, since the permission can come back.
	if got, want := recentPaths(t, recent, "alice"), []string{"media/open.txt"}; !slices.Equal(got, want) {
		t.Fatalf("listed = %v, want %v", got, want)
	}
	if stored, err := store.list("alice"); err != nil || len(stored) != 2 {
		t.Fatalf("stored = %v, %v; want the unreadable entry kept", stored, err)
	}
	// Recorded: skipped, like a folder, without refusing the rest of the batch.
	if err := recent.Clear("alice"); err != nil {
		t.Fatal(err)
	}
	if err := recent.Record(context.Background(), "alice", []string{"media/open.txt", "media/locked.txt"}); err != nil {
		t.Fatal(err)
	}
	if stored, err := store.list("alice"); err != nil || len(stored) != 1 || stored[0].Path != "media/open.txt" {
		t.Fatalf("stored = %v, %v; want only media/open.txt", stored, err)
	}
}

func TestRecentFilesRecoverFromAnUnreadableList(t *testing.T) {
	recent, store, fs := newTestRecentFiles(t)
	if err := fs.WriteFile("/srv/media/a.txt", nil, 0644); err != nil {
		t.Fatal(err)
	}
	if err := fs.MkdirAll("/data/recent", 0755); err != nil {
		t.Fatal(err)
	}
	if err := fs.WriteFile(store.file("alice"), []byte(`[{"path":`), 0600); err != nil {
		t.Fatal(err)
	}
	if got := recentPaths(t, recent, "alice"); len(got) != 0 {
		t.Fatalf("unreadable list = %v, want empty", got)
	}
	if err := recent.Record(context.Background(), "alice", []string{"media/a.txt"}); err != nil {
		t.Fatalf("Record over an unreadable list: %v", err)
	}
	if got, want := recentPaths(t, recent, "alice"), []string{"media/a.txt"}; !slices.Equal(got, want) {
		t.Fatalf("after Record = %v, want %v", got, want)
	}
}
