//go:build linux

package service

import (
	"context"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"syscall"
	"testing"

	"github.com/spf13/afero"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// place writes path with mode exactly, whatever the umask.
func place(t *testing.T, path, content string, mode os.FileMode) {
	t.Helper()
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(path, mode); err != nil {
		t.Fatal(err)
	}
}

func folder(t *testing.T, path string, mode os.FileMode) {
	t.Helper()
	if err := os.Mkdir(path, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(path, mode); err != nil {
		t.Fatal(err)
	}
}

// modeOf is the permission, set-id and sticky bits as stat shows them.
func modeOf(t *testing.T, path string) uint32 {
	t.Helper()
	var stat syscall.Stat_t
	if err := syscall.Lstat(path, &stat); err != nil {
		t.Fatal(err)
	}
	return stat.Mode & 0o7777
}

// refusingChmodFS answers a mode change of one path as the kernel does for an item
// someone else owns.
type refusingChmodFS struct {
	filesystem.FS
	refused string
}

func (f *refusingChmodFS) ChmodFile(file afero.File, mode os.FileMode) error {
	if file.Name() == f.refused {
		return &fs.PathError{Op: "chmod", Path: file.Name(), Err: syscall.EPERM}
	}
	return f.FS.ChmodFile(file, mode)
}

func TestSetModeChangesOnlyThePermissionBits(t *testing.T) {
	root := t.TempDir()
	tool := filepath.Join(root, "tool")
	place(t, tool, "#!/bin/sh\n", 0o755|os.ModeSetuid)
	shared := filepath.Join(root, "shared")
	folder(t, shared, 0o777|os.ModeSticky)
	// Neither needs opening to change: the owner restores access to an unreadable file,
	// and a FIFO is never opened, so nothing waits for a writer.
	locked := filepath.Join(root, "locked")
	place(t, locked, "locked", 0)
	pipe := filepath.Join(root, "pipe")
	if err := syscall.Mkfifo(pipe, 0o600); err != nil {
		t.Fatal(err)
	}
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "home", Path: root}}})
	ctx := context.Background()

	if mode, err := svc.SetMode(ctx, "home/tool", 0o700); err != nil || mode != 0o700 {
		t.Fatalf("SetMode(tool) = %o, %v", mode, err)
	}
	if got := modeOf(t, tool); got != 0o4700 {
		t.Fatalf("tool mode = %o, want 4700: set-user-ID kept", got)
	}
	if mode, err := svc.SetMode(ctx, "home/shared", 0o755); err != nil || mode != 0o755 {
		t.Fatalf("SetMode(shared) = %o, %v", mode, err)
	}
	if got := modeOf(t, shared); got != 0o1755 {
		t.Fatalf("shared mode = %o, want 1755: sticky kept", got)
	}
	for path, want := range map[string]fs.FileMode{"home/locked": 0o600, "home/pipe": 0o640} {
		if mode, err := svc.SetMode(ctx, path, want); err != nil || mode != want {
			t.Errorf("SetMode(%s) = %o, %v, want %o", path, mode, err, want)
		}
	}
	if _, err := svc.SetMode(ctx, "home/tool", 0o6755); !errors.Is(err, ErrInvalidOperation) {
		t.Fatalf("SetMode with set-id bits = %v, want ErrInvalidOperation", err)
	}
	if got := modeOf(t, tool); got != 0o4700 {
		t.Fatalf("a refused mode changed tool to %o", got)
	}
}

// The kernel marks a removed file's path with " (deleted)", which a live name can end with too.
func TestSetModeChangesItemsNamedLikeARemovedFile(t *testing.T) {
	home := t.TempDir()
	notes := filepath.Join(home, "notes (deleted)")
	place(t, notes, "notes", 0o644)
	folder(t, filepath.Join(home, "old (deleted)"), 0o755)
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: []model.MountPoint{{Name: "home", Path: home}}})

	for path, want := range map[string]fs.FileMode{"home/notes (deleted)": 0o600, "home/old (deleted)": 0o700} {
		if mode, err := svc.SetMode(context.Background(), path, want); err != nil || mode != want {
			t.Errorf("SetMode(%s) = %o, %v, want %o", path, mode, err, want)
		}
	}

	removed := filepath.Join(home, "removed")
	place(t, removed, "gone", 0o644)
	file, err := os.Open(removed)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	if err := os.Remove(removed); err != nil {
		t.Fatal(err)
	}
	if got, deleted, ok := openFilePath(file); !ok || !deleted || got != removed {
		t.Fatalf("openFilePath(removed) = %q, %v, %v, want %q, deleted", got, deleted, ok, removed)
	}
}

// A link swapped in after the Lstat, to an outside file, folder or FIFO, is never followed.
func TestChangeModeRefusesALinkSwappedInAfterTheLstat(t *testing.T) {
	home := t.TempDir()
	outside := t.TempDir()
	secret := filepath.Join(outside, "secret")
	place(t, secret, "secret", 0o600)
	fsys := filesystem.NewOsFS()
	homeMounts := newMounts(fsys, fixedMounts([]model.MountPoint{{Name: "home", Path: home}}))
	for name, create := range map[string]func(string) error{
		"file":   func(path string) error { return os.WriteFile(path, nil, 0o600) },
		"folder": func(path string) error { return os.Mkdir(path, 0o700) },
		"pipe":   func(path string) error { return syscall.Mkfifo(path, 0o600) },
	} {
		path := filepath.Join(home, name)
		if err := create(path); err != nil {
			t.Fatal(err)
		}
		info, err := os.Lstat(path)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.RemoveAll(path); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(secret, path); err != nil {
			t.Fatal(err)
		}
		if _, err := changeMode(fsys, homeMounts, nil, path, info, 0o666); err == nil {
			t.Errorf("%s swapped for a link: changeMode succeeded", name)
		}
		if got := modeOf(t, secret); got != 0o600 {
			t.Fatalf("%s swapped for a link: the outside file became %o", name, got)
		}
	}
}

func TestSetModeRefusesLinksReadOnlyMountsAndOthersItems(t *testing.T) {
	home, photos, mountList := symlinkFixture(t)
	if err := os.Chmod(photos, 0o755); err != nil {
		t.Fatal(err)
	}
	archive := t.TempDir()
	kept := filepath.Join(archive, "kept.txt")
	place(t, kept, "kept", 0o644)
	theirs := filepath.Join(home, "theirs.txt")
	place(t, theirs, "theirs", 0o644)
	mountList = append(mountList, model.MountPoint{Name: "archive", Path: archive, ReadOnly: true})
	svc := NewFileService(&refusingChmodFS{FS: filesystem.NewOsFS(), refused: theirs}, FileServiceConfig{MountPoints: mountList})
	ctx := context.Background()

	if _, err := svc.SetMode(ctx, "home/shortcut", 0o700); !errors.Is(err, ErrLinkMode) {
		t.Fatalf("SetMode(link) = %v, want ErrLinkMode", err)
	}
	if got := modeOf(t, photos); got != 0o755 {
		t.Fatalf("the link's target changed to %o", got)
	}
	if _, err := svc.SetMode(ctx, "archive/kept.txt", 0o600); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("SetMode on a read-only mount = %v, want ErrPermissionDenied", err)
	}
	if got := modeOf(t, kept); got != 0o644 {
		t.Fatalf("read-only item changed to %o", got)
	}
	if _, err := svc.SetMode(ctx, "home/theirs.txt", 0o600); !errors.Is(err, ErrModeRefused) {
		t.Fatalf("SetMode refused by the kernel = %v, want ErrModeRefused", err)
	}
}

func TestPropertiesTellsWhetherPermissionsCanChange(t *testing.T) {
	home, photos, mountList := symlinkFixture(t)
	if err := os.Chmod(photos, 0o755); err != nil {
		t.Fatal(err)
	}
	place(t, filepath.Join(home, "script"), "#!/bin/sh\necho hi\n", 0o644)
	place(t, filepath.Join(home, "notes.txt"), "notes", 0o640)
	archive := t.TempDir()
	place(t, filepath.Join(archive, "kept.txt"), "kept", 0o644)
	mountList = append(mountList, model.MountPoint{Name: "archive", Path: archive, ReadOnly: true})
	ctx := context.Background()
	permissions := func(svc FileService, path string) model.ItemPermissions {
		t.Helper()
		props, err := svc.Properties(ctx, []string{path})
		if err != nil || props.Items[0].Permissions == nil {
			t.Fatalf("Properties(%s) = %+v, %v", path, props, err)
		}
		return *props.Items[0].Permissions
	}

	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList})
	for path, want := range map[string]model.ItemPermissions{
		"home/script":      {Mode: 0o644, Runnable: true, Editable: true},
		"home/notes.txt":   {Mode: 0o640, Editable: true},
		"home/photos":      {Mode: 0o755, Runnable: true, Editable: true},
		"home/shortcut":    {Mode: 0o777, Locked: model.PermissionLockSymlink},
		"archive/kept.txt": {Mode: 0o644, Locked: model.PermissionLockReadOnly},
	} {
		if got := permissions(svc, path); got != want {
			t.Errorf("%s: permissions = %+v, want %+v", path, got, want)
		}
	}

	// A NAS worker runs as the account's identity, which need not own the item.
	other := Identity{UID: uint32(os.Geteuid()) + 1, GID: uint32(os.Getegid())}
	theirs := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList, Identity: &other})
	want := model.ItemPermissions{Mode: 0o640, Locked: model.PermissionLockNotOwner}
	if got := permissions(theirs, "home/notes.txt"); got != want {
		t.Errorf("another identity's permissions = %+v, want %+v", got, want)
	}

	props, err := svc.Properties(ctx, []string{"home/notes.txt", "home/script"})
	if err != nil || props.Items[0].Permissions != nil || props.Items[1].Permissions != nil {
		t.Fatalf("a selection of two described permissions: %+v, %v", props, err)
	}
}

func TestChmodJobAppliesTheFolderModeToItsContents(t *testing.T) {
	home := t.TempDir()
	project := filepath.Join(home, "project")
	folder(t, project, 0o755)
	sub := filepath.Join(project, "sub")
	folder(t, sub, 0o700)
	notes := filepath.Join(sub, "notes.txt")
	place(t, notes, "notes", 0o664)
	build := filepath.Join(sub, "build.sh")
	place(t, build, "#!/bin/sh\n", 0o744)
	// Group execute alone does not make a program: only the owner's bit counts.
	groupRun := filepath.Join(sub, "group-run")
	place(t, groupRun, "x", 0o654)
	theirs := filepath.Join(project, "theirs.txt")
	place(t, theirs, "theirs", 0o600)
	outside := filepath.Join(home, "outside.txt")
	place(t, outside, "outside", 0o600)
	if err := os.Symlink(outside, filepath.Join(project, "link")); err != nil {
		t.Fatal(err)
	}
	pipe := filepath.Join(project, "pipe")
	if err := syscall.Mkfifo(pipe, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(pipe, 0o644); err != nil {
		t.Fatal(err)
	}
	mountList := []model.MountPoint{{Name: "home", Path: home}}
	fsys := &refusingChmodFS{FS: filesystem.NewOsFS(), refused: theirs}
	mode := uint32(0o750)

	job := runJobOn(t, fsys, mountList, model.JobParams{Type: model.JobTypeChmod, SourcePath: "home/project", Mode: &mode})
	if job.State != model.JobStateCompleted || job.Progress != 100 || job.Skipped != 1 {
		t.Fatalf("job = %s %d%% skipped %d (%s), want completed 100%% with theirs.txt skipped", job.State, job.Progress, job.Skipped, job.Error)
	}
	for path, want := range map[string]uint32{
		project:  0o755, // only its contents change
		sub:      0o750,
		notes:    0o640,
		build:    0o750,
		groupRun: 0o640,
		theirs:   0o600,
		outside:  0o600, // the link is not followed
		pipe:     0o644,
	} {
		if got := modeOf(t, path); got != want {
			t.Errorf("%s: mode %o, want %o", filepath.Base(path), got, want)
		}
	}
}

func TestChmodJobNeedsAModeAndAWritableFolder(t *testing.T) {
	home := t.TempDir()
	folder(t, filepath.Join(home, "project"), 0o755)
	archive := t.TempDir()
	mountList := []model.MountPoint{{Name: "home", Path: home}, {Name: "archive", Path: archive, ReadOnly: true}}
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList})
	ctx := context.Background()
	tooWide, valid := uint32(0o4755), uint32(0o755)
	for _, params := range []model.JobParams{
		{Type: model.JobTypeChmod, SourcePath: "home/project"},
		{Type: model.JobTypeChmod, SourcePath: "home/project", Mode: &tooWide},
		{Type: model.JobTypeDelete, SourcePath: "home/project", Mode: &valid},
	} {
		if _, err := svc.Create(ctx, params); !errors.Is(err, ErrInvalidJobParams) {
			t.Errorf("Create(%+v) = %v, want ErrInvalidJobParams", params, err)
		}
	}
	if _, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeChmod, SourcePath: "archive", Mode: &valid}); !errors.Is(err, ErrPermissionDenied) {
		t.Errorf("chmod on a read-only mount = %v, want ErrPermissionDenied", err)
	}
}

func TestChmodJobSkipsAReadOnlyMountInsideTheFolder(t *testing.T) {
	home := t.TempDir()
	project := filepath.Join(home, "project")
	folder(t, project, 0o755)
	media := filepath.Join(project, "media")
	folder(t, media, 0o755)
	film := filepath.Join(media, "film.mkv")
	place(t, film, "film", 0o644)
	docs := filepath.Join(project, "docs")
	folder(t, docs, 0o755)
	notes := filepath.Join(docs, "notes.txt")
	place(t, notes, "notes", 0o644)
	mountList := []model.MountPoint{{Name: "home", Path: home}, {Name: "media", Path: media, ReadOnly: true}}
	mode := uint32(0o750)

	job := runJobOn(t, filesystem.NewOsFS(), mountList, model.JobParams{Type: model.JobTypeChmod, SourcePath: "home/project", Mode: &mode})
	if job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %s skipped %d (%s), want completed with the media mount skipped", job.State, job.Skipped, job.Error)
	}
	for path, want := range map[string]uint32{docs: 0o750, notes: 0o640, media: 0o755, film: 0o644} {
		if got := modeOf(t, path); got != want {
			t.Errorf("%s: mode %o, want %o", filepath.Base(path), got, want)
		}
	}
}

// swappingFS swaps folder for a link to target once the walk has listed folder's parent, as
// someone racing the walk would.
type swappingFS struct {
	filesystem.FS
	parent, folder, target string
}

func (f *swappingFS) ReadDirLimit(name string, limit int) ([]fs.DirEntry, bool, error) {
	entries, truncated, err := f.FS.ReadDirLimit(name, limit)
	if name == f.parent && err == nil {
		if err := os.RemoveAll(f.folder); err != nil {
			return nil, false, err
		}
		if err := os.Symlink(f.target, f.folder); err != nil {
			return nil, false, err
		}
	}
	return entries, truncated, err
}

func TestChmodJobLeavesAReadOnlyMountReachedThroughASwappedFolder(t *testing.T) {
	home := t.TempDir()
	protected := filepath.Join(home, "protected")
	folder(t, protected, 0o755)
	secret := filepath.Join(protected, "secret")
	place(t, secret, "secret", 0o600)
	project := filepath.Join(home, "project")
	folder(t, project, 0o755)
	folder(t, filepath.Join(project, "sub"), 0o700)
	mountList := []model.MountPoint{{Name: "home", Path: home}, {Name: "protected", Path: protected, ReadOnly: true}}
	fsys := &swappingFS{FS: filesystem.NewOsFS(), parent: project, folder: filepath.Join(project, "sub"), target: protected}
	mode := uint32(0o750)

	job := runJobOn(t, fsys, mountList, model.JobParams{Type: model.JobTypeChmod, SourcePath: "home/project", Mode: &mode})
	// The walk lists the link's target, then each item it reached is skipped; the link
	// itself is left alone, as any link is.
	if job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %s skipped %d (%s), want completed with secret skipped", job.State, job.Skipped, job.Error)
	}
	if got := modeOf(t, secret); got != 0o600 {
		t.Fatalf("a file on the read-only mount changed to %o", got)
	}
}

// clearingSetgidFS changes modes as the kernel does for a caller outside the item's group.
type clearingSetgidFS struct{ filesystem.FS }

func (f clearingSetgidFS) ChmodFile(file afero.File, mode os.FileMode) error {
	return f.FS.ChmodFile(file, mode&^os.ModeSetgid)
}

func TestSetModeReportsAClearedSharedGroupBit(t *testing.T) {
	home := t.TempDir()
	shared := filepath.Join(home, "shared")
	folder(t, shared, 0o775|os.ModeSetgid)
	mountList := []model.MountPoint{{Name: "home", Path: home}}
	svc := NewFileService(clearingSetgidFS{filesystem.NewOsFS()}, FileServiceConfig{MountPoints: mountList})

	if _, err := svc.SetMode(context.Background(), "home/shared", 0o755); !errors.Is(err, ErrSharedGroupCleared) {
		t.Fatalf("SetMode = %v, want ErrSharedGroupCleared", err)
	}
	if got := modeOf(t, shared); got != 0o775 {
		t.Fatalf("shared mode = %o, want the old 775 put back", got)
	}
}

func TestClearsSetgidOnlyForACallerOutsideTheGroup(t *testing.T) {
	shared := fs.ModeDir | fs.ModeSetgid | 0o775
	owner := filesystem.Owner{UID: 1000, GID: 2000}
	for _, test := range []struct {
		name  string
		mode  fs.FileMode
		who   Identity
		clear bool
	}{
		{"outside the group", shared, Identity{UID: 1000, GID: 1000, Groups: []uint32{3000}}, true},
		{"primary group", shared, Identity{UID: 1000, GID: 2000}, false},
		{"supplementary group", shared, Identity{UID: 1000, GID: 1000, Groups: []uint32{3000, 2000}}, false},
		{"root", shared, Identity{}, false},
		{"no setgid", fs.ModeDir | 0o775, Identity{UID: 1000, GID: 1000}, false},
	} {
		if got := clearsSetgid(test.mode, owner, test.who); got != test.clear {
			t.Errorf("%s: clearsSetgid = %v, want %v", test.name, got, test.clear)
		}
	}
}

// unprivilegedUID is the owner a run as root gives its items: nobody.
const unprivilegedUID = 65534

// outsideGroup is an identity that owns paths, which this process created, without their
// group. Root is exempt from the group check, so as root the paths go to an unprivileged uid.
func outsideGroup(t *testing.T, paths ...string) *Identity {
	t.Helper()
	uid := os.Geteuid()
	if uid == 0 {
		uid = unprivilegedUID
		for _, path := range paths {
			if err := os.Lchown(path, uid, -1); err != nil {
				t.Fatal(err)
			}
		}
	}
	return &Identity{UID: uint32(uid), GID: uint32(os.Getegid()) + 1}
}

func TestSetModeRefusesToClearASharedGroupBit(t *testing.T) {
	home := t.TempDir()
	shared := filepath.Join(home, "shared")
	folder(t, shared, 0o775|os.ModeSetgid)
	mountList := []model.MountPoint{{Name: "home", Path: home}}
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList, Identity: outsideGroup(t, shared)})
	ctx := context.Background()

	props, err := svc.Properties(ctx, []string{"home/shared"})
	if err != nil {
		t.Fatal(err)
	}
	want := model.ItemPermissions{Mode: 0o775, Runnable: true, Locked: model.PermissionLockNotInGroup}
	if got := *props.Items[0].Permissions; got != want {
		t.Fatalf("permissions = %+v, want %+v", got, want)
	}
	if _, err := svc.SetMode(ctx, "home/shared", 0o755); !errors.Is(err, ErrNotInItemGroup) {
		t.Fatalf("SetMode = %v, want ErrNotInItemGroup", err)
	}
	if got := modeOf(t, shared); got != 0o2775 {
		t.Fatalf("shared mode = %o, want 2775 untouched", got)
	}
}

func TestChmodJobSkipsAnItemWhoseSharedGroupBitWouldClear(t *testing.T) {
	home := t.TempDir()
	project := filepath.Join(home, "project")
	folder(t, project, 0o755)
	shared := filepath.Join(project, "shared")
	folder(t, shared, 0o775|os.ModeSetgid)
	notes := filepath.Join(shared, "notes.txt")
	place(t, notes, "notes", 0o664)
	mountList := []model.MountPoint{{Name: "home", Path: home}}
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList, Identity: outsideGroup(t, project, shared, notes)})
	mode := uint32(0o750)

	job := runJobWith(t, svc, model.JobParams{Type: model.JobTypeChmod, SourcePath: "home/project", Mode: &mode})
	if job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %s skipped %d (%s), want completed with shared skipped", job.State, job.Skipped, job.Error)
	}
	if got := modeOf(t, shared); got != 0o2775 {
		t.Errorf("shared mode = %o, want 2775 untouched", got)
	}
	if got := modeOf(t, notes); got != 0o640 {
		t.Errorf("notes mode = %o, want 640", got)
	}
}
