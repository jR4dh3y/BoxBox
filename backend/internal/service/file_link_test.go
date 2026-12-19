package service

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func TestCreateLinkStoresARelativeTargetAndNeverReplaces(t *testing.T) {
	home, photos, mountList := symlinkFixture(t)
	if err := os.MkdirAll(filepath.Join(home, "links"), 0o755); err != nil {
		t.Fatal(err)
	}
	// A user's own file already has the first name.
	taken := filepath.Join(home, "links", "Link to a.jpg")
	if err := os.WriteFile(taken, []byte("mine"), 0o644); err != nil {
		t.Fatal(err)
	}
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList})

	info, err := svc.CreateLink(context.Background(), "home/links", "Link to a.jpg", "home/photos/a.jpg")
	if err != nil {
		t.Fatal(err)
	}
	if info.Name != "Link to a 2.jpg" || info.Path != "home/links/Link to a 2.jpg" || info.IsDir || info.Link != model.LinkToFile {
		t.Fatalf("created %+v, want home/links/Link to a 2.jpg, a link to a file", info)
	}
	if target, err := os.Readlink(filepath.Join(home, "links", "Link to a 2.jpg")); err != nil || target != "../photos/a.jpg" {
		t.Fatalf("link target = %q, %v; want ../photos/a.jpg", target, err)
	}
	if data, _ := os.ReadFile(taken); string(data) != "mine" {
		t.Fatal("an existing file was replaced")
	}

	// A link to a folder keeps the whole folder name when numbered.
	for _, want := range []string{"Link to photos", "Link to photos 2"} {
		info, err := svc.CreateLink(context.Background(), "home", "Link to photos", "home/photos")
		if err != nil || info.Name != want || info.IsDir || info.Link != model.LinkToFolder {
			t.Fatalf("CreateLink(photos) = %+v, %v; want a link to a folder named %q", info, err, want)
		}
	}
	requireTargetIntact(t, photos)
}

// A listing describes each link as itself, and says what it points to only
// when that is inside the mount.
func TestListDescribesLinksAsThemselves(t *testing.T) {
	home, _, mountList := symlinkFixture(t)
	for name, target := range map[string]string{
		"to-file":   "photos/a.jpg",
		"dangling":  "photos/missing",
		"escaping":  t.TempDir(),
		"climbing":  "../" + filepath.Base(home),
		"to-folder": "photos",
	} {
		if err := os.Symlink(target, filepath.Join(home, name)); err != nil {
			t.Fatal(err)
		}
	}
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList})
	list, err := svc.List(context.Background(), "home")
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]model.LinkTarget{
		"shortcut":  model.LinkToFolder,
		"to-folder": model.LinkToFolder,
		"to-file":   model.LinkToFile,
		"dangling":  model.NoLinkTarget,
		"escaping":  model.NoLinkTarget,
		"climbing":  model.LinkToFolder,
		"photos":    model.NoLinkTarget,
	}
	for _, item := range list.Items {
		expected, ok := want[item.Name]
		if !ok {
			t.Fatalf("unexpected entry %q", item.Name)
		}
		if item.IsDir != (item.Name == "photos") {
			t.Errorf("%s isDir = %v; only the real folder is a folder", item.Name, item.IsDir)
		}
		if item.Link != expected {
			t.Errorf("%s link = %d, want %d", item.Name, item.Link, expected)
		}
	}
}

// A relative link means something else once it moves; one that would point
// outside the mount from its new place stays where it was.
func TestMovingALinkOutOfItsMountIsRefused(t *testing.T) {
	home, photos, mountList := symlinkFixture(t)
	deep := filepath.Join(home, "a", "b")
	if err := os.MkdirAll(deep, 0o755); err != nil {
		t.Fatal(err)
	}
	link := filepath.Join(deep, "up")
	if err := os.Symlink("../../photos", link); err != nil {
		t.Fatal(err)
	}
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList})
	if err := svc.Rename(context.Background(), "home/a/b/up", "home/up"); !errors.Is(err, ErrLinkLeavesMount) {
		t.Fatalf("Rename to a shallower folder error = %v, want ErrLinkLeavesMount", err)
	}
	jobs := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList})
	if _, err := jobs.Create(context.Background(), model.JobParams{Type: model.JobTypeMove, SourcePath: "home/a/b/up", DestPath: "home/up"}); !errors.Is(err, ErrLinkLeavesMount) {
		t.Fatalf("move job error = %v, want ErrLinkLeavesMount", err)
	}
	if target, err := os.Readlink(link); err != nil || target != "../../photos" {
		t.Fatalf("the link moved or changed: %q, %v", target, err)
	}
	requireMissing(t, filepath.Join(home, "up"))

	// A move that keeps the target inside the mount is allowed.
	if err := svc.Rename(context.Background(), "home/a/b/up", "home/a/b/kept"); err != nil {
		t.Fatal(err)
	}
	requireTargetIntact(t, photos)
}

func TestCreateLinkStaysInsideOneMount(t *testing.T) {
	home, _, mountList := symlinkFixture(t)
	outside := t.TempDir()
	if err := os.Symlink(outside, filepath.Join(home, "escape")); err != nil {
		t.Fatal(err)
	}
	other := t.TempDir()
	if err := os.WriteFile(filepath.Join(other, "b.txt"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	mountList = append(mountList,
		model.MountPoint{Name: "other", Path: other},
		model.MountPoint{Name: "shelf", Path: t.TempDir(), ReadOnly: true},
		// Not made yet; a link named "link" in home would make it.
		model.MountPoint{Name: "reserved", Path: filepath.Join(home, "link"), ReadOnly: true},
	)
	svc := NewFileService(filesystem.NewOsFS(), FileServiceConfig{MountPoints: mountList})

	for _, c := range []struct {
		folder, target string
		want           error
	}{
		{"home", "other/b.txt", ErrCrossMountLink},
		{"home", "home/escape", ErrPermissionDenied},
		{"shelf", "shelf", ErrPermissionDenied},
		{"home/photos/a.jpg", "home/photos", ErrNotDirectory},
		{"home", "home/photos/a.jpg", ErrPermissionDenied},
	} {
		if _, err := svc.CreateLink(context.Background(), c.folder, "link", c.target); !errors.Is(err, c.want) {
			t.Errorf("CreateLink(%s -> %s) error = %v, want %v", c.folder, c.target, err, c.want)
		}
	}
	if _, err := os.Lstat(filepath.Join(home, "link")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("a refused link was created: %v", err)
	}
}

// swapBeforeSymlink runs swap just before the link is made, after every check.
type swapBeforeSymlink struct {
	filesystem.FS
	swap func() error
}

func (f swapBeforeSymlink) Symlink(oldname, newname string) error {
	if err := f.swap(); err != nil {
		return err
	}
	return f.FS.Symlink(oldname, newname)
}

// A folder swapped for a link into a read-only mount after its check gets the
// link for a moment; CreateLink takes it back and refuses.
func TestCreateLinkUndoesALinkThatLandedInAReadOnlyMount(t *testing.T) {
	home, photos, mountList := symlinkFixture(t)
	links, media := filepath.Join(home, "links"), filepath.Join(home, "media")
	for _, folder := range []string{links, media} {
		if err := os.Mkdir(folder, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	mountList = append(mountList, model.MountPoint{Name: "media", Path: media, ReadOnly: true})
	fsys := swapBeforeSymlink{FS: filesystem.NewOsFS(), swap: func() error {
		return errors.Join(os.Rename(links, links+"-old"), os.Symlink(media, links))
	}}
	svc := NewFileService(fsys, FileServiceConfig{MountPoints: mountList})
	if _, err := svc.CreateLink(context.Background(), "home/links", "a", "home/photos/a.jpg"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("CreateLink error = %v, want ErrPermissionDenied", err)
	}
	if entries, _ := os.ReadDir(media); len(entries) != 0 {
		t.Fatalf("the read-only mount kept %v", entries)
	}
	requireTargetIntact(t, photos)
}

// A move that asks checks each link it renames: merging a folder into one at
// another depth must not let a relative link point outside the mount.
func TestAskingMoveKeepsLinksInsideTheirMount(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/x", "x")
	jobs.write("a/dir/keep", "k")
	if err := os.MkdirAll(filepath.Join(jobs.root, "a/deep/dir"), 0o755); err != nil {
		t.Fatal(err)
	}
	// a/x from a/deep/dir; from a/dir it would be the folder above mount a.
	if err := os.Symlink("../../x", filepath.Join(jobs.root, "a/deep/dir/up")); err != nil {
		t.Fatal(err)
	}
	id := jobs.start(model.JobTypeMove, "a/deep/dir", "a/dir")
	jobs.answer(id, jobs.question(id), model.AnswerMerge, false)
	failure := jobs.question(id)
	if failed, ok := failure.Body.(model.FailedQuestion); !ok || failed.Path != "a/deep/dir/up" || failed.Error != ErrLinkLeavesMount.Error() {
		t.Fatalf("question = %#v, want the link refused", failure.Body)
	}
	jobs.answer(id, failure, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.exists("a/dir/up") || !jobs.exists("a/deep/dir/up") {
		t.Fatal("the refused link moved")
	}
}

// Moved onto the file its target names, a link would name itself. It is
// refused before anything at the destination changes.
func TestAMoveRefusesALinkThatWouldNameItself(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dest/link", "old")
	jobs.write("a/dest/dir/link", "old in dir")
	for _, link := range []struct{ path, target string }{{"a/src/link", "../dest/link"}, {"a/src/dir/link", "../../dest/dir/link"}} {
		if err := os.MkdirAll(filepath.Join(jobs.root, filepath.Dir(link.path)), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(link.target, filepath.Join(jobs.root, link.path)); err != nil {
			t.Fatal(err)
		}
	}
	_, err := jobs.svc.Create(context.Background(), model.JobParams{Type: model.JobTypeMove, SourcePath: "a/src/link", DestPath: "a/dest/link", Ask: true})
	if !errors.Is(err, ErrLinkNamesItself) {
		t.Fatalf("move job error = %v, want ErrLinkNamesItself", err)
	}

	// Inside a merged folder the worker asks about the replace, then refuses it.
	id := jobs.start(model.JobTypeMove, "a/src/dir", "a/dest/dir")
	jobs.answer(id, jobs.question(id), model.AnswerMerge, false)
	jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
	failure := jobs.question(id)
	if failed, ok := failure.Body.(model.FailedQuestion); !ok || failed.Error != ErrLinkNamesItself.Error() {
		t.Fatalf("question = %#v, want the link refused", failure.Body)
	}
	if jobs.read("a/dest/dir/link") != "old in dir" || len(jobs.hidden("a/dest/dir")) != 0 {
		t.Fatal("the destination changed before the link was refused")
	}
	jobs.answer(id, failure, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("a/dest/link") != "old" || jobs.read("a/dest/dir/link") != "old in dir" {
		t.Fatal("a refused move changed the destination")
	}
	for _, link := range []string{"a/src/link", "a/src/dir/link"} {
		if _, err := os.Readlink(filepath.Join(jobs.root, link)); err != nil {
			t.Fatalf("%s moved: %v", link, err)
		}
	}
}

// A link that names itself only through another link passes the check by
// text and fails in place; the replaced file comes back.
func TestAFailedLinkMoveKeepsTheReplacedFile(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dest/link", "old")
	if err := os.Symlink("link", filepath.Join(jobs.root, "a/dest/other")); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(jobs.root, "a/src"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("../dest/other", filepath.Join(jobs.root, "a/src/link")); err != nil {
		t.Fatal(err)
	}
	id := jobs.start(model.JobTypeMove, "a/src/link", "a/dest/link")
	jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
	failure := jobs.question(id)
	if _, ok := failure.Body.(model.FailedQuestion); !ok {
		t.Fatalf("question = %#v, want the link refused in place", failure.Body)
	}
	jobs.answer(id, failure, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("a/dest/link") != "old" || len(jobs.hidden("a/dest")) != 0 {
		t.Fatalf("a/dest/link = %q, hidden = %v", jobs.read("a/dest/link"), jobs.hidden("a/dest"))
	}
	if target, err := os.Readlink(filepath.Join(jobs.root, "a/src/link")); err != nil || target != "../dest/other" {
		t.Fatalf("the link did not go back: %q, %v", target, err)
	}
}
