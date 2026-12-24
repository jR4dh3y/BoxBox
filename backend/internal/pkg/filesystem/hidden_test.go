package filesystem

import (
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/spf13/afero"
)

// Model a platform where OpenFile follows a swapped link after Lstat.
type swappedHiddenList struct{ FS }

func (s swappedHiddenList) OpenFile(_ string, _ int, _ os.FileMode) (afero.File, error) {
	return s.Open("/other")
}

func TestHiddenListRejectsDifferentOpenedFile(t *testing.T) {
	fsys := NewMemMapFS()
	for _, path := range []string{"/.hidden", "/other"} {
		if err := fsys.WriteFile(path, []byte("name\n"), 0644); err != nil {
			t.Fatal(err)
		}
	}
	if _, _, err := readHiddenList(swappedHiddenList{fsys}, "/.hidden"); !errors.Is(err, ErrHiddenListUnusable) {
		t.Fatalf("swapped list: %v", err)
	}
}

func TestHiddenListPinsResolvedAncestors(t *testing.T) {
	base, err := filepath.EvalSymlinks(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	parent := filepath.Join(base, "parent")
	dir := filepath.Join(parent, "child")
	outside := filepath.Join(base, "outside")
	for _, folder := range []string{dir, filepath.Join(outside, "child")} {
		if err := os.MkdirAll(folder, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	fsys := NewOsFS()
	if _, err := fsys.SetHidden(dir, "inside", true); err != nil {
		t.Fatal(err)
	}
	target := filepath.Join(outside, "child", HiddenListName)
	if err := os.WriteFile(target, []byte("outside\n"), 0o600); err != nil {
		t.Fatal(err)
	}

	portable, err := walkResolvedFolder(dir)
	if err != nil {
		t.Fatal(err)
	}
	portable.Close()
	folder, path, close, err := fsys.hiddenFolder(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer close()
	if err := os.Rename(parent, filepath.Join(base, "moved")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("outside", parent); err != nil {
		t.Skip(err)
	}

	// A handle opened before the swap still reads and edits the original list.
	data, info, err := readHiddenList(folder, path)
	if err != nil || string(data) != "inside\n" {
		t.Fatalf("pinned read = %q, %v", data, err)
	}
	if err := ReplaceFile(folder, path, []byte("changed\n"), info); err != nil {
		t.Fatal(err)
	}
	if err := folder.Remove(path); err != nil {
		t.Fatal(err)
	}

	// A new lookup must reject the symlink even when both file checks would agree.
	if data, err := fsys.ReadHiddenList(dir); err == nil || len(data) != 0 {
		t.Fatalf("redirected read = %q, %v", data, err)
	}
	if _, err := fsys.SetHidden(dir, "new", true); err == nil {
		t.Fatal("redirected write succeeded")
	}
	if _, err := fsys.SetHidden(dir, "outside", false); err == nil {
		t.Fatal("redirected removal succeeded")
	}
	if data, err := os.ReadFile(target); err != nil || string(data) != "outside\n" {
		t.Fatalf("outside list = %q, %v", data, err)
	}
	if root, err := walkResolvedFolder(dir); err == nil {
		root.Close()
		t.Fatal("portable walk accepted a symlink")
	}
}
