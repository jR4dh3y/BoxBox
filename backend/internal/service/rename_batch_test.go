package service

import (
	"bytes"
	"context"
	"errors"
	"image"
	"image/jpeg"
	"io/fs"
	"os"
	"path/filepath"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func renameFixture(t *testing.T, names ...string) (FileService, string) {
	t.Helper()
	root := t.TempDir()
	for _, name := range names {
		if err := os.WriteFile(filepath.Join(root, name), []byte(name), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	files := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: root}}})
	return files, root
}

func contents(t *testing.T, root string) map[string]string {
	t.Helper()
	entries, err := os.ReadDir(root)
	if err != nil {
		t.Fatal(err)
	}
	found := map[string]string{}
	for _, e := range entries {
		data, _ := os.ReadFile(filepath.Join(root, e.Name()))
		found[e.Name()] = string(data)
	}
	return found
}

func TestRenameBatchSwapsShiftsAndRefusesWithoutTouchingAnything(t *testing.T) {
	ctx := context.Background()
	files, root := renameFixture(t, "a.txt", "b.txt", "c.txt", "keep.txt")

	// A swap and a shift: each name another item gives up is free.
	results, err := files.RenameBatch(ctx, []BatchRename{
		{Path: "media/a.txt", Name: "b.txt"},
		{Path: "media/b.txt", Name: "a.txt"},
		{Path: "media/c.txt", Name: "d.txt"},
		{Path: "media/keep.txt", Name: "keep.txt"},
	}, true)
	if err != nil {
		t.Fatalf("%v %+v", err, results)
	}
	want := map[string]string{"a.txt": "b.txt", "b.txt": "a.txt", "d.txt": "c.txt", "keep.txt": "keep.txt"}
	if got := contents(t, root); len(got) != len(want) || got["a.txt"] != "b.txt" || got["b.txt"] != "a.txt" || got["d.txt"] != "c.txt" {
		t.Fatalf("after renaming: %v", got)
	}
	if results[3].Status != RenameUnchanged || results[0].Status != RenameDone || results[0].NewPath != "media/b.txt" {
		t.Fatalf("statuses: %+v", results)
	}

	// A taken name, two items given one name, and a bad name block the batch.
	before := contents(t, root)
	results, err = files.RenameBatch(ctx, []BatchRename{
		{Path: "media/a.txt", Name: "keep.txt"},
		{Path: "media/b.txt", Name: "same.txt"},
		{Path: "media/d.txt", Name: "same.txt"},
		{Path: "media/keep.txt", Name: "bad/name"},
		{Path: "media/gone.txt", Name: "x.txt"},
	}, true)
	if !errors.Is(err, ErrBatchRenameBlocked) {
		t.Fatalf("blocked batch: %v", err)
	}
	statuses := []BatchRenameStatus{RenameTaken, RenameDuplicate, RenameDuplicate, RenameInvalid, RenameMissing}
	for i, status := range statuses {
		if results[i].Status != status {
			t.Errorf("item %d: %s, want %s (%s)", i, results[i].Status, status, results[i].Message)
		}
	}
	if after := contents(t, root); len(after) != len(before) || after["a.txt"] != before["a.txt"] {
		t.Fatalf("a refused batch changed files: %v", after)
	}

	// A dry run checks and renames nothing.
	if _, err := files.RenameBatch(ctx, []BatchRename{{Path: "media/a.txt", Name: "z.txt"}}, false); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(root, "z.txt")); !os.IsNotExist(err) {
		t.Fatal("a dry run renamed a file")
	}
}

func TestContentTypesFlagsExtensionsThatLie(t *testing.T) {
	files, root := renameFixture(t)
	var photo bytes.Buffer
	if err := jpeg.Encode(&photo, image.NewGray(image.Rect(0, 0, 8, 8)), nil); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"IMG_2044.png", "IMG_2045.jpg"} {
		if err := os.WriteFile(filepath.Join(root, name), photo.Bytes(), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	checks, err := files.ContentTypes(context.Background(), []string{"media/IMG_2044.png", "media/IMG_2045.jpg", "media/missing.png"})
	if err != nil {
		t.Fatal(err)
	}
	if !checks[0].Mismatch || checks[0].Type != "a JPEG image" || checks[1].Mismatch || checks[2].Type != "" {
		t.Fatalf("checks: %+v", checks)
	}
}

type partialRollbackFS struct {
	filesystem.FS
	failTarget   string
	blockRestore string
}

func (f *partialRollbackFS) RenameNoReplace(oldname, newname string) error {
	if filepath.Base(newname) == f.failTarget {
		return fs.ErrExist
	}
	if filepath.Base(newname) == f.blockRestore {
		return fs.ErrExist
	}
	return f.FS.RenameNoReplace(oldname, newname)
}

type singleFileEditAuth struct {
	owner   string
	allowed string
}

func (a singleFileEditAuth) IsOwner(u string) bool { return u == a.owner }
func (a singleFileEditAuth) CanSeePath(u, p string) bool {
	return u == a.owner || model.NormalizeGrantPath(p) == a.allowed
}
func (a singleFileEditAuth) CheckPath(_ context.Context, u, p, _ string, _ AccessAction) error {
	if a.CanSeePath(u, p) {
		return nil
	}
	return ErrPermissionDenied
}
func (a singleFileEditAuth) FilterMounts(_ string, all []model.MountPoint) []model.MountPoint {
	return all
}
func (a singleFileEditAuth) EffectiveCapabilities(string, string, bool) (model.GrantCapabilities, bool) {
	return model.GrantCapabilities{}, false
}
func (a singleFileEditAuth) VisibleRoots(u string) (bool, []string) {
	return u == a.owner, []string{a.allowed}
}

func TestRenameBatchAuthorizesDestinationsRejectsNestedAndReportsPartialRollback(t *testing.T) {
	ctx := context.Background()

	t.Run("destination authorization and reserved trash name", func(t *testing.T) {
		root := t.TempDir()
		if err := os.WriteFile(filepath.Join(root, "shared.txt"), []byte("ok"), 0o644); err != nil {
			t.Fatal(err)
		}
		files := NewFileService(filesystem.NewOsFS(), FileServiceConfig{
			MountPoints: []model.MountPoint{{Name: "media", Path: root}},
			Authorizer:  singleFileEditAuth{owner: "owner", allowed: "media/shared.txt"},
		})
		samCtx := authcontext.WithUsername(ctx, "sam")
		results, err := files.RenameBatch(samCtx, []BatchRename{{Path: "media/shared.txt", Name: "ungranted.txt"}}, true)
		if !errors.Is(err, ErrBatchRenameBlocked) || results[0].Status != RenameDenied {
			t.Fatalf("ungranted destination allowed: err=%v results=%+v", err, results)
		}
		ownerCtx := authcontext.WithUsername(ctx, "owner")
		results, err = files.RenameBatch(ownerCtx, []BatchRename{{Path: "media/shared.txt", Name: model.TrashStorageDirName}}, false)
		if !errors.Is(err, ErrBatchRenameBlocked) || results[0].Status != RenameInvalid {
			t.Fatalf("reserved trash destination allowed: err=%v results=%+v", err, results)
		}
	})

	t.Run("nested folder and child rejected in preview", func(t *testing.T) {
		root := t.TempDir()
		if err := os.MkdirAll(filepath.Join(root, "dir"), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(root, "dir", "child.txt"), []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
		files := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: root}}})
		results, err := files.RenameBatch(ctx, []BatchRename{
			{Path: "media/dir", Name: "renamed"},
			{Path: "media/dir/child.txt", Name: "new.txt"},
		}, false)
		if !errors.Is(err, ErrBatchRenameBlocked) || results[1].Status != RenameInvalid {
			t.Fatalf("nested rename not blocked: err=%v results=%+v", err, results)
		}
	})

	t.Run("partial rollback reports actual remaining path", func(t *testing.T) {
		root := t.TempDir()
		for _, name := range []string{"a.txt", "b.txt"} {
			if err := os.WriteFile(filepath.Join(root, name), []byte(name), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		fsys := &partialRollbackFS{FS: filesystem.NewOsFS(), failTarget: "b2.txt", blockRestore: "a.txt"}
		files := NewFileService(fsys, FileServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: root}}})
		results, err := files.RenameBatch(ctx, []BatchRename{
			{Path: "media/a.txt", Name: "a2.txt"},
			{Path: "media/b.txt", Name: "b2.txt"},
		}, true)
		if !errors.Is(err, ErrBatchRenameBlocked) {
			t.Fatalf("expected error, got %v", err)
		}
		if results[0].NewPath != "media/a2.txt" {
			t.Fatalf("unrestored item reported %q, want media/a2.txt (%+v)", results[0].NewPath, results[0])
		}
		if results[1].NewPath != "media/b.txt" {
			t.Fatalf("untouched item reported %q, want media/b.txt (%+v)", results[1].NewPath, results[1])
		}
	})

	t.Run("symlink renamed to its own target is blocked", func(t *testing.T) {
		root := t.TempDir()
		if err := os.WriteFile(filepath.Join(root, "b"), []byte("target"), 0o644); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink("b", filepath.Join(root, "a")); err != nil {
			t.Skipf("symlinks unavailable: %v", err)
		}
		files := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "media", Path: root}}})
		results, err := files.RenameBatch(ctx, []BatchRename{
			{Path: "media/a", Name: "b"},
			{Path: "media/b", Name: "c"},
		}, true)
		if !errors.Is(err, ErrBatchRenameBlocked) || results[0].Status != RenameInvalid {
			t.Fatalf("self-pointing link rename was not blocked: err=%v results=%+v", err, results)
		}
	})
}
