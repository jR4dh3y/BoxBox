package service

import (
	"archive/zip"
	"context"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
	"unicode/utf8"

	"github.com/spf13/afero"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func TestCompressArchiveNamesFollowTheDesktopApp(t *testing.T) {
	cases := []struct {
		sources []string
		isDir   bool
		want    string
	}{
		{[]string{"home/a.txt"}, false, "a.zip"},
		{[]string{"home/archive.tar.gz"}, false, "archive.tar.zip"},
		{[]string{"home/my.folder"}, true, "my.folder.zip"},
		{[]string{"home/.bashrc"}, false, ".bashrc.zip"},
		{[]string{"home/a.txt", "home/b"}, false, "Archive.zip"},
	}
	for _, c := range cases {
		if got := compressArchiveName(c.sources, c.isDir); got != c.want {
			t.Errorf("compressArchiveName(%v) = %q, want %q", c.sources, got, c.want)
		}
	}
	taken := map[string]bool{"Archive.zip": true, "Archive 2.zip": true}
	got, err := claimUnusedName("Archive.zip", false, func(name string) error {
		if taken[name] {
			return fs.ErrExist
		}
		return nil
	})
	if err != nil || got != "Archive 3.zip" {
		t.Fatalf("claimUnusedName = %q, %v; want Archive 3.zip", got, err)
	}
	if got := numberedName("Link to photos", true, 2); got != "Link to photos 2" {
		t.Fatalf("a folder keeps its whole name: got %q", got)
	}
}

// compressFixture builds home/docs/{a.txt, sub/b.txt, escape -> outside}, home/notes.md
// and a user's own home/Archive.zip.
func compressFixture(t *testing.T) (home string, mountList []model.MountPoint) {
	t.Helper()
	home = t.TempDir()
	outside := t.TempDir()
	for name, content := range map[string]string{
		"docs/a.txt":     "alpha",
		"docs/sub/b.txt": "beta",
		"notes.md":       "notes",
		"Archive.zip":    "not a zip",
	} {
		path := filepath.Join(home, name)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(outside, "secret"), []byte("secret"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(outside, filepath.Join(home, "docs", "escape")); err != nil {
		t.Fatal(err)
	}
	return home, []model.MountPoint{{Name: "home", Path: home}}
}

func zipNames(t *testing.T, path string) []string {
	t.Helper()
	reader, err := zip.OpenReader(path)
	if err != nil {
		t.Fatal(err)
	}
	defer reader.Close()
	var names []string
	for _, file := range reader.File {
		names = append(names, file.Name)
	}
	return names
}

func requireNoArchiveTemp(t *testing.T, folder string) {
	t.Helper()
	entries, err := os.ReadDir(folder)
	if err != nil {
		t.Fatal(err)
	}
	for _, entry := range entries {
		if strings.HasPrefix(entry.Name(), compressTempPrefix) {
			t.Fatalf("unfinished archive left behind: %s", entry.Name())
		}
	}
}

func TestCompressJobPublishesAtTheFirstFreeNameWithoutLinks(t *testing.T) {
	home, mountList := compressFixture(t)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList})
	job, err := svc.Create(ctx, model.JobParams{
		Type:        model.JobTypeCompress,
		SourcePaths: []string{"home/docs", "home/notes.md"},
		DestPath:    "home",
	})
	if err != nil {
		t.Fatal(err)
	}
	if job.SourcePath != "home/docs" || job.DestPath != "home/Archive 2.zip" {
		t.Fatalf("created job source %q, destination %q", job.SourcePath, job.DestPath)
	}
	// Another writer takes that name before the job runs.
	if err := os.WriteFile(filepath.Join(home, "Archive 2.zip"), []byte("taken"), 0o644); err != nil {
		t.Fatal(err)
	}
	updates, stop := svc.Watch(ctx)
	defer stop()
	svc.Start(ctx)
	defer svc.Stop()
	done := waitForJob(t, svc, job.ID)

	if done.State != model.JobStateCompleted || done.DestPath != "home/Archive 3.zip" {
		t.Fatalf("job = %s (%s) at %q, want completed at home/Archive 3.zip", done.State, done.Error, done.DestPath)
	}
	// The socket's completion names the archive, so no client keeps the name guessed at creation.
	for update := range updates {
		if update.State.IsTerminal() {
			if got := update.Update(); got.State != model.JobStateCompleted || got.DestPath != "home/Archive 3.zip" {
				t.Fatalf("terminal update = %+v, want completed at home/Archive 3.zip", got)
			}
			break
		}
	}
	want := []string{"docs/", "docs/a.txt", "docs/sub/", "docs/sub/b.txt", "notes.md"}
	if got := zipNames(t, filepath.Join(home, "Archive 3.zip")); !slices.Equal(got, want) {
		t.Fatalf("archive entries = %v, want %v", got, want)
	}
	for name, content := range map[string]string{"Archive.zip": "not a zip", "Archive 2.zip": "taken"} {
		if data, _ := os.ReadFile(filepath.Join(home, name)); string(data) != content {
			t.Fatalf("%s was replaced", name)
		}
	}
	requireNoArchiveTemp(t, home)
}

func TestCompressJobIntoTheFolderItArchivesLeavesItselfOut(t *testing.T) {
	home, mountList := compressFixture(t)
	job := runJob(t, mountList, model.JobParams{
		Type:        model.JobTypeCompress,
		SourcePaths: []string{"home/docs"},
		DestPath:    "home/docs",
	})
	if job.State != model.JobStateCompleted || job.DestPath != "home/docs/docs.zip" {
		t.Fatalf("job = %s (%s) at %q", job.State, job.Error, job.DestPath)
	}
	want := []string{"docs/", "docs/a.txt", "docs/sub/", "docs/sub/b.txt"}
	if got := zipNames(t, filepath.Join(home, "docs", "docs.zip")); !slices.Equal(got, want) {
		t.Fatalf("archive entries = %v, want %v", got, want)
	}
}

func TestCompressJobRefusesInvalidRequests(t *testing.T) {
	home, mountList := compressFixture(t)
	other := t.TempDir()
	mountList = append(mountList,
		model.MountPoint{Name: "shelf", Path: other, ReadOnly: true},
		// Not made yet; the archive's first name would make it.
		model.MountPoint{Name: "reserved", Path: filepath.Join(home, "notes.zip"), ReadOnly: true},
	)
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList})
	for _, c := range []struct {
		params model.JobParams
		want   error
	}{
		{model.JobParams{Type: model.JobTypeCompress, SourcePath: "home/notes.md"}, ErrInvalidJobParams},
		{model.JobParams{Type: model.JobTypeCopy, SourcePaths: []string{"home/notes.md"}, DestPath: "home/x"}, ErrInvalidJobParams},
		{model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/docs/escape"}}, ErrPermissionDenied},
		{model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "shelf"}, ErrPermissionDenied},
		{model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "home/notes.md"}, ErrNotDirectory},
		{model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "home"}, ErrPermissionDenied},
	} {
		if _, err := svc.Create(context.Background(), c.params); err == nil || !errors.Is(err, c.want) {
			t.Errorf("Create(%+v) error = %v, want %v", c.params, err, c.want)
		}
	}
	requireNoArchiveTemp(t, home)
}

// Compress only adds a file to its folder, so a read-only mount below the
// folder does not stop it.
func TestCompressJobWritesBesideANestedReadOnlyMount(t *testing.T) {
	home, mountList := compressFixture(t)
	if err := os.Mkdir(filepath.Join(home, "media"), 0o755); err != nil {
		t.Fatal(err)
	}
	mountList = append(mountList, model.MountPoint{Name: "media", Path: filepath.Join(home, "media"), ReadOnly: true})
	job := runJob(t, mountList, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "home"})
	if job.State != model.JobStateCompleted || job.DestPath != "home/notes.zip" {
		t.Fatalf("job = %s (%s) at %q, want completed at home/notes.zip", job.State, job.Error, job.DestPath)
	}
}

// Only the archive a running job is writing is left out; a user's file with the
// same kind of name is content.
func TestCompressJobLeavesOutOnlyLiveArchives(t *testing.T) {
	home, mountList := compressFixture(t)
	mine := filepath.Join(home, "docs", compressTempPrefix+"mine")
	live := filepath.Join(home, "docs", compressTempPrefix+"live")
	for _, path := range []string{mine, live} {
		if err := os.WriteFile(path, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	temps := NewArchiveTemps()
	// Stands for another job that is still writing this file.
	temps.add(live, nil)
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mountList, ArchiveTemps: temps})
	job, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/docs"}, DestPath: "home"})
	if err != nil {
		t.Fatal(err)
	}
	svc.Start(ctx)
	defer svc.Stop()
	if done := waitForJob(t, svc, job.ID); done.State != model.JobStateCompleted {
		t.Fatalf("job = %s (%s)", done.State, done.Error)
	}
	want := []string{"docs/", "docs/" + compressTempPrefix + "mine", "docs/a.txt", "docs/sub/", "docs/sub/b.txt"}
	if got := zipNames(t, filepath.Join(home, "docs.zip")); !slices.Equal(got, want) {
		t.Fatalf("archive entries = %v, want %v", got, want)
	}
}

// archiveCreateFS runs before and after a compress job creates its hidden archive.
type archiveCreateFS struct {
	filesystem.FS
	before, after func()
}

func (f archiveCreateFS) OpenFile(name string, flag int, perm os.FileMode) (afero.File, error) {
	if !strings.HasPrefix(filepath.Base(name), compressTempPrefix) {
		return f.FS.OpenFile(name, flag, perm)
	}
	if f.before != nil {
		f.before()
	}
	file, err := f.FS.OpenFile(name, flag, perm)
	if err == nil && f.after != nil {
		f.after()
	}
	return file, err
}

func mustRun(t *testing.T, step func() error) func() {
	return func() {
		if err := step(); err != nil {
			t.Error(err)
		}
	}
}

// The folder is checked when the job starts; planning can take minutes, and a
// folder swapped for a link into a read-only mount must not receive the file.
func TestCompressJobRefusesAFolderSwappedIntoAReadOnlyMount(t *testing.T) {
	home, mountList := compressFixture(t)
	out, media := filepath.Join(home, "out"), filepath.Join(home, "media")
	for _, folder := range []string{out, media} {
		if err := os.Mkdir(folder, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	mountList = append(mountList, model.MountPoint{Name: "media", Path: media, ReadOnly: true})
	swap := mustRun(t, func() error {
		return errors.Join(os.Rename(out, out+"-old"), os.Symlink(media, out))
	})
	job := runJobOn(t, archiveCreateFS{FS: filesystem.NewOsFS(), before: swap}, mountList,
		model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "home/out"})
	if job.State != model.JobStateFailed || job.Error != ErrPermissionDenied.Error() {
		t.Fatalf("job = %s (%s), want failed with permission denied", job.State, job.Error)
	}
	if entries, _ := os.ReadDir(media); len(entries) != 0 {
		t.Fatalf("the read-only mount received %v", entries)
	}
}

// A folder renamed while the archive is written takes the unfinished file with
// it; the failed job removes it there.
func TestCompressJobCleansUpInItsRenamedFolder(t *testing.T) {
	home, mountList := compressFixture(t)
	out, moved := filepath.Join(home, "out"), filepath.Join(home, "moved")
	if err := os.Mkdir(out, 0o755); err != nil {
		t.Fatal(err)
	}
	rename := mustRun(t, func() error { return os.Rename(out, moved) })
	job := runJobOn(t, archiveCreateFS{FS: filesystem.NewOsFS(), after: rename}, mountList,
		model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/docs"}, DestPath: "home/out"})
	if job.State != model.JobStateFailed || job.Error != errArchiveFolderMoved.Error() {
		t.Fatalf("job = %s (%s), want failed because the folder moved", job.State, job.Error)
	}
	requireNoArchiveTemp(t, moved)
}

// onSourceOpen runs a test hook before the archive reads each source file.
type onSourceOpen struct {
	filesystem.FS
	before func()
}

func (c onSourceOpen) Open(name string) (afero.File, error) {
	c.before()
	return c.FS.Open(name)
}

func TestCancelledCompressJobRemovesItsUnfinishedArchive(t *testing.T) {
	home, mountList := compressFixture(t)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	var jobID string
	var svc JobService
	svc = NewJobService(onSourceOpen{FS: filesystem.NewOsFS(), before: func() { _ = svc.Cancel(ctx, jobID) }}, nil, JobServiceConfig{MountPoints: mountList})
	job, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/docs"}})
	if err != nil {
		t.Fatal(err)
	}
	jobID = job.ID
	svc.Start(ctx)
	defer svc.Stop()

	if done := waitForJob(t, svc, job.ID); done.State != model.JobStateCancelled {
		t.Fatalf("job state = %s (%s), want cancelled", done.State, done.Error)
	}
	// The worker removes the file after the state changes; give it the moment it needs.
	deadline := time.Now().Add(2 * time.Second)
	for {
		entries, _ := os.ReadDir(home)
		leftover := slices.ContainsFunc(entries, func(entry os.DirEntry) bool {
			return strings.HasPrefix(entry.Name(), compressTempPrefix) || entry.Name() == "docs.zip"
		})
		if !leftover {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("cancelled job left an archive in %v", entries)
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func waitForJob(t *testing.T, svc JobService, id string) *model.Job {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for time.Now().Before(deadline) {
		current, err := svc.Get(context.Background(), id)
		if err != nil {
			t.Fatal(err)
		}
		if current.State.IsTerminal() {
			return current
		}
		time.Sleep(5 * time.Millisecond)
	}
	t.Fatal("job did not finish")
	return nil
}

// Folder downloads and share downloads leave out an archive a compress job is
// still writing, as the job's own plans do, and refuse to open it alone.
func TestDownloadsLeaveOutLiveArchives(t *testing.T) {
	fsys := filesystem.NewMemMapFS()
	setupShareTestFS(fsys)
	live := "/data/media/subdir/" + compressTempPrefix + "live"
	for _, path := range []string{live, "/data/media/subdir/kept.txt"} {
		if err := fsys.WriteFile(path, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	temps := NewArchiveTemps()
	temps.add(live, nil)
	ctx := context.Background()
	files := NewFileService(fsys, FileServiceConfig{MountPoints: shareTestMounts(), ArchiveTemps: temps})
	shares := NewShareService(fsys, ShareServiceConfig{DataDir: "/data", Mounts: shareTestMounts, ArchiveTemps: temps})
	share, err := shares.Create(ctx, "owner", "media/subdir", ShareSettings{Permissions: model.SharePermissions{View: true, Download: true}}, time.Time{})
	if err != nil {
		t.Fatal(err)
	}
	downloads := map[string]func() (*DirectoryArchive, error){
		"file":  func() (*DirectoryArchive, error) { return files.PrepareDirectoryArchive(ctx, "media/subdir") },
		"share": func() (*DirectoryArchive, error) { return shares.PrepareDirectoryArchive(ctx, share.Token, "") },
	}
	for name, prepare := range downloads {
		archive, err := prepare()
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		var names []string
		for _, entry := range archive.plan.entries {
			names = append(names, entry.archiveName)
		}
		if want := []string{"subdir/", "subdir/kept.txt"}; !slices.Equal(names, want) {
			t.Fatalf("%s download entries = %v, want %v", name, names, want)
		}
	}

	single, err := shares.Create(ctx, "owner", "media/subdir/"+compressTempPrefix+"live", ShareSettings{Permissions: model.SharePermissions{View: true, Download: true}}, time.Time{})
	if err != nil {
		t.Fatal(err)
	}
	opens := map[string]func(name string) (File, *model.FileInfo, error){
		"file": func(name string) (File, *model.FileInfo, error) { return files.OpenFile(ctx, "media/subdir/"+name) },
		"share item": func(name string) (File, *model.FileInfo, error) {
			return shares.OpenForRecipientPath(ctx, share.Token, name)
		},
	}
	for name, open := range opens {
		if _, _, err := open(compressTempPrefix + "live"); !errors.Is(err, ErrArchiveUnfinished) {
			t.Fatalf("%s: opening the live archive error = %v, want ErrArchiveUnfinished", name, err)
		}
		file, _, err := open("kept.txt")
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		_ = file.Close()
	}
	if _, _, err := shares.OpenForRecipient(ctx, single.Token); !errors.Is(err, ErrArchiveUnfinished) {
		t.Fatalf("file share of the live archive error = %v, want ErrArchiveUnfinished", err)
	}
	// Once the job ends, the name is an ordinary file.
	temps.remove(live)
	file, _, err := files.OpenFile(ctx, "media/subdir/"+compressTempPrefix+"live")
	if err != nil {
		t.Fatal(err)
	}
	_ = file.Close()
}

// publishFS runs during the rename that publishes the archive.
type publishFS struct {
	filesystem.FS
	rename func(fsys filesystem.FS, oldpath, newpath string) error
}

func (f publishFS) RenameNoReplace(oldpath, newpath string) error {
	return f.rename(f.FS, oldpath, newpath)
}

// A cancel that lands while the archive is being published, during the name
// search or right after the rename, leaves no archive and a cancelled job.
func TestCompressJobCancelledWhilePublishingLeavesNoArchive(t *testing.T) {
	cases := map[string]func(fsys filesystem.FS, oldpath, newpath string, cancel func()) error{
		"during the name search": func(_ filesystem.FS, _, _ string, cancel func()) error {
			cancel()
			return fs.ErrExist
		},
		"after the rename": func(fsys filesystem.FS, oldpath, newpath string, cancel func()) error {
			err := fsys.RenameNoReplace(oldpath, newpath)
			cancel()
			return err
		},
	}
	for name, publish := range cases {
		t.Run(name, func(t *testing.T) {
			home, mountList := compressFixture(t)
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			var jobID string
			var svc JobService
			renames := 0
			fsys := publishFS{FS: filesystem.NewOsFS(), rename: func(fsys filesystem.FS, oldpath, newpath string) error {
				renames++
				return publish(fsys, oldpath, newpath, func() { _ = svc.Cancel(ctx, jobID) })
			}}
			svc = NewJobService(fsys, nil, JobServiceConfig{MountPoints: mountList})
			job, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/docs"}})
			if err != nil {
				t.Fatal(err)
			}
			jobID = job.ID
			svc.Start(ctx)
			done := waitForJob(t, svc, job.ID)
			// Stop waits for the worker's cleanup.
			svc.Stop()
			if done.State != model.JobStateCancelled {
				t.Fatalf("job = %s (%s), want cancelled", done.State, done.Error)
			}
			if renames != 1 {
				t.Fatalf("publish tried %d names after the cancel, want 1", renames)
			}
			requireNoArchiveTemp(t, home)
			if _, err := os.Lstat(filepath.Join(home, "docs.zip")); !errors.Is(err, fs.ErrNotExist) {
				t.Fatalf("cancelled job published docs.zip: %v", err)
			}
		})
	}
}

func TestGeneratedNamesFitFilesystemLimit(t *testing.T) {
	for _, name := range []string{strings.Repeat("a", 252) + ".zip", "Link to " + strings.Repeat("猫", 85) + ".txt"} {
		for _, n := range []int{1, 2, 10000} {
			got := numberedName(name, false, n)
			if len(got) > 255 || !utf8.ValidString(got) || !strings.HasSuffix(got, filepath.Ext(name)) || (n > 1 && got == numberedName(name, false, n-1)) {
				t.Fatalf("invalid candidate %d: %q", n, got)
			}
		}
	}
}

func TestCompressRefusesSelectedLiveArchive(t *testing.T) {
	home, mounts := compressFixture(t)
	temps := NewArchiveTemps()
	temps.add(filepath.Join(home, "Archive.zip"), nil)
	svc := NewJobService(filesystem.NewOsFS(), nil, JobServiceConfig{MountPoints: mounts, ArchiveTemps: temps})
	_, err := svc.Create(context.Background(), model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/Archive.zip"}})
	if !errors.Is(err, ErrArchiveUnfinished) {
		t.Fatalf("selected live archive: %v", err)
	}
}

func TestRenamedFolderOmitsRunningArchive(t *testing.T) {
	home, mounts := compressFixture(t)
	out := filepath.Join(home, "out")
	if err := os.Mkdir(out, 0o755); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	temps := NewArchiveTemps()
	fsys := filesystem.NewOsFS()
	started, resume := make(chan struct{}), make(chan struct{})
	// Hold the job at its first source read, with the temporary ZIP open.
	svc := NewJobService(onSourceOpen{FS: fsys, before: func() {
		close(started)
		<-resume
	}}, nil, JobServiceConfig{MountPoints: mounts, ArchiveTemps: temps})
	job, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{"home/notes.md"}, DestPath: "home/out"})
	if err != nil {
		t.Fatal(err)
	}
	svc.Start(ctx)
	defer svc.Stop()
	defer close(resume)
	select {
	case <-started:
	case <-time.After(5 * time.Second):
		t.Fatalf("job %s never opened its source", job.ID)
	}
	moved := filepath.Join(home, "moved")
	if err := os.Rename(out, moved); err != nil {
		t.Fatal(err)
	}
	entries, err := os.ReadDir(moved)
	if err != nil || len(entries) != 1 {
		t.Fatalf("temporary files: %v, %v", entries, err)
	}
	files := NewFileService(fsys, FileServiceConfig{MountPoints: mounts, ArchiveTemps: temps})
	archive, err := files.PrepareDirectoryArchive(ctx, "home/moved")
	if err != nil {
		t.Fatal(err)
	}
	if len(archive.plan.entries) != 1 {
		t.Error("folder download includes a running ZIP")
	}
	path := "home/moved/" + entries[0].Name()
	if file, _, err := files.OpenFile(ctx, path); !errors.Is(err, ErrArchiveUnfinished) {
		if file != nil {
			_ = file.Close()
		}
		t.Errorf("direct download: %v", err)
	}
	if _, err := svc.Create(ctx, model.JobParams{Type: model.JobTypeCompress, SourcePaths: []string{path}}); !errors.Is(err, ErrArchiveUnfinished) {
		t.Errorf("compress selected archive: %v", err)
	}
}
