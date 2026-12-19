package service

import (
	"context"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"syscall"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func TestTransferRechecksFoldersBetweenSteps(t *testing.T) {
	j := newAskingJobs(t, nil)
	j.write("b/out/one", "first")
	j.write("outside/keep", "safe")
	transfer := askingTransfer{s: j.svc, destReal: filepath.Join(j.root, "b")}
	if err := transfer.confirm(filepath.Join(j.root, "b/out/one")); err != nil {
		t.Fatal(err)
	}
	j.swapForLink("b/out", "outside")
	if err := transfer.confirm(filepath.Join(j.root, "b/out/two")); err == nil {
		t.Fatal("trusted the previous folder check")
	}
}

func TestSkippedChildNeverChangesLinkedFolderMode(t *testing.T) {
	j := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{"child": -1}})
	j.write("a/in/child", "data")
	j.write("outside/keep", "safe")
	j.chmod("outside", 0700)
	j.chmod("a/in", 0755)
	id := j.start(model.JobTypeCopy, "a/in", "b/out")
	q := j.question(id)
	j.swapForLink("b/out", "outside")
	j.answer(id, q, model.AnswerSkip, true)
	j.finished(id)
	info, err := os.Stat(filepath.Join(j.root, "outside"))
	if err != nil || info.Mode().Perm() != 0700 {
		t.Fatalf("outside folder changed: %v %v", info, err)
	}
}

type retryRemovalFS struct {
	filesystem.FS
	failed bool
}

func (f *retryRemovalFS) RenameNoReplace(string, string) error { return syscall.EXDEV }
func (f *retryRemovalFS) Remove(path string) error {
	if !f.failed {
		f.failed = true
		return fs.ErrPermission
	}
	return f.FS.Remove(path)
}

func TestMoveRetryPreservesSourceEdits(t *testing.T) {
	j := newAskingJobs(t, &retryRemovalFS{FS: filesystem.NewOsFS()})
	j.write("a/file", "original")
	id := j.start(model.JobTypeMove, "a/file", "b/file")
	q := j.question(id)
	j.write("a/file", "new contents")
	j.answer(id, q, model.AnswerRetry, false)
	j.answer(id, j.question(id), model.AnswerSkip, false)
	j.finished(id)
	if j.read("a/file") != "new contents" || j.read("b/file") != "original" {
		t.Fatal("lost the original copy or later edits")
	}
}

func TestCopyCleanupPreservesReplacement(t *testing.T) {
	j := newAskingJobs(t, nil)
	j.write("a/file", "original")
	j.write("b/new", "replacement")
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	target := filepath.Join(j.root, "b/file")
	err := j.svc.copyFile(ctx, filepath.Join(j.root, "a/file"), target, "", func(int64) {
		if err := os.Rename(filepath.Join(j.root, "b/new"), target); err != nil {
			t.Fatal(err)
		}
		cancel()
	})
	if !errors.Is(err, context.Canceled) || j.read("b/file") != "replacement" {
		t.Fatalf("cleanup removed replacement: %v", err)
	}
}

func TestAskingBacklogIsBounded(t *testing.T) {
	j := newAskingJobs(t, nil)
	j.svc.asking.perOwner = 1
	j.write("a/file", "source")
	j.write("b/file", "conflict")
	id := j.start(model.JobTypeCopy, "a/file", "b/file")
	j.question(id)
	for range cap(j.svc.asking.pending) {
		j.start(model.JobTypeCopy, "a/file", "b/file")
	}
	_, err := j.svc.Create(context.Background(), model.JobParams{Type: model.JobTypeCopy, SourcePath: "a/file", DestPath: "b/file", Ask: true})
	if !errors.Is(err, ErrJobQueueFull) {
		t.Fatalf("overflow: %v", err)
	}
	jobs, err := j.svc.List(context.Background())
	if err != nil || len(jobs) != 1+cap(j.svc.asking.pending) {
		t.Fatalf("unexpected retained jobs: %d, %v", len(jobs), err)
	}
}

func TestReplaceCancellationPreservesNewOccupant(t *testing.T) {
	j := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{"child": -1}})
	j.write("a/in/child", "data")
	j.write("b/out/old", "original")
	id := j.start(model.JobTypeCopy, "a/in", "b/out")
	j.answer(id, j.question(id), model.AnswerReplace, false)
	j.question(id)
	if err := os.Rename(filepath.Join(j.root, "b/out"), filepath.Join(j.root, "b/partial")); err != nil {
		t.Fatal(err)
	}
	j.write("b/out/new", "other")
	if err := j.svc.Cancel(context.Background(), id); err != nil {
		t.Fatal(err)
	}
	j.finished(id)
	j.stop() // Cancel reports completion before the worker rolls back.
	if j.read("b/out/new") != "other" || j.read("b/out (old 1)/old") != "original" {
		t.Fatal("rollback lost the new occupant or the saved original")
	}
}

func TestGeneratedTransferNamesRespectMissingReadOnlyMounts(t *testing.T) {
	j := newAskingJobs(t, nil)
	for _, label := range []string{"copy", "old"} {
		target := filepath.Join(j.root, "b/foo")
		j.svc.mounts.list = fixedMounts([]model.MountPoint{
			{Name: "b", Path: filepath.Dir(target)},
			{Name: "protected", Path: target + " (" + label + " 1)", ReadOnly: true},
		})
		transfer := askingTransfer{s: j.svc}
		if _, err := transfer.freeName(target, label); !errors.Is(err, ErrPermissionDenied) {
			t.Fatalf("%s: %v", label, err)
		}
	}
}
