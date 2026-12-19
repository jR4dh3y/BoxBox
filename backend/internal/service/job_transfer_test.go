package service

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/spf13/afero"
)

// askingJobs runs a job service over two real folders, mounts "a" and "b".
type askingJobs struct {
	t    *testing.T
	svc  *jobService
	root string
	// stop stops the service once, without cancelling its context.
	stop func()
}

func newAskingJobs(t *testing.T, fsys filesystem.FS) *askingJobs {
	t.Helper()
	return newAskingJobsWithWorkers(t, fsys, 1)
}

func newAskingJobsWithWorkers(t *testing.T, fsys filesystem.FS, workers int) *askingJobs {
	t.Helper()
	root := t.TempDir()
	for _, mount := range []string{"a", "b"} {
		if err := os.Mkdir(filepath.Join(root, mount), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if fsys == nil {
		fsys = filesystem.NewOsFS()
	}
	svc := NewJobService(fsys, nil, JobServiceConfig{Workers: workers, MountPoints: []model.MountPoint{
		{Name: "a", Path: filepath.Join(root, "a")},
		{Name: "b", Path: filepath.Join(root, "b")},
	}}).(*jobService)
	ctx, cancel := context.WithCancel(context.Background())
	svc.Start(ctx)
	stop := sync.OnceFunc(svc.Stop)
	t.Cleanup(func() {
		cancel()
		stop()
	})
	return &askingJobs{t: t, svc: svc, root: root, stop: stop}
}

func (j *askingJobs) write(path, content string) {
	j.t.Helper()
	full := filepath.Join(j.root, path)
	if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
		j.t.Fatal(err)
	}
	if err := os.WriteFile(full, []byte(content), 0o644); err != nil {
		j.t.Fatal(err)
	}
}

// read returns a file's content, or "<none>" when nothing is at path.
func (j *askingJobs) read(path string) string {
	j.t.Helper()
	data, err := os.ReadFile(filepath.Join(j.root, path))
	if errors.Is(err, fs.ErrNotExist) {
		return "<none>"
	}
	if err != nil {
		j.t.Fatal(err)
	}
	return string(data)
}

func (j *askingJobs) exists(path string) bool {
	_, err := os.Lstat(filepath.Join(j.root, path))
	return err == nil
}

func (j *askingJobs) start(jobType model.JobType, source, destination string) string {
	j.t.Helper()
	job, err := j.svc.Create(context.Background(), model.JobParams{Type: jobType, SourcePath: source, DestPath: destination, Ask: true})
	if err != nil {
		j.t.Fatal(err)
	}
	return job.ID
}

// until polls the job until ready accepts it.
func (j *askingJobs) until(id string, ready func(*model.Job) bool) *model.Job {
	j.t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for {
		job, err := j.svc.Get(context.Background(), id)
		if err != nil {
			j.t.Fatal(err)
		}
		if ready(job) {
			return job
		}
		if time.Now().After(deadline) {
			j.t.Fatalf("job stayed %s: %+v", job.State, job)
		}
		time.Sleep(2 * time.Millisecond)
	}
}

func (j *askingJobs) question(id string) *model.JobQuestion {
	j.t.Helper()
	job := j.until(id, func(job *model.Job) bool { return job.State == model.JobStateWaiting || job.State.IsTerminal() })
	if job.State != model.JobStateWaiting || job.Question == nil {
		j.t.Fatalf("job did not ask: %+v", job)
	}
	return job.Question
}

func (j *askingJobs) answer(id string, question *model.JobQuestion, answer model.JobAnswer, rest bool) {
	j.t.Helper()
	if _, err := j.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: question.ID, Answer: answer, ApplyToRest: rest}); err != nil {
		j.t.Fatalf("answer %s: %v", answer, err)
	}
}

func (j *askingJobs) finished(id string) *model.Job {
	j.t.Helper()
	return j.until(id, func(job *model.Job) bool { return job.State.IsTerminal() })
}

func conflictOf(t *testing.T, question *model.JobQuestion) model.ConflictQuestion {
	t.Helper()
	conflict, ok := question.Body.(model.ConflictQuestion)
	if !ok {
		t.Fatalf("question = %#v, want a conflict", question.Body)
	}
	return conflict
}

func TestAskingCopyAnswersAFileConflict(t *testing.T) {
	for _, tt := range []struct {
		answer         model.JobAnswer
		taken, renamed string
		skipped        int
	}{
		{answer: model.AnswerSkip, taken: "old", renamed: "<none>", skipped: 1},
		{answer: model.AnswerRename, taken: "old", renamed: "new"},
		{answer: model.AnswerReplace, taken: "new", renamed: "<none>"},
	} {
		t.Run(string(tt.answer), func(t *testing.T) {
			jobs := newAskingJobs(t, nil)
			jobs.write("a/f.txt", "new")
			jobs.write("b/f.txt", "old")
			events, stop := jobs.svc.Watch(context.Background())
			defer stop()
			id := jobs.start(model.JobTypeCopy, "a/f.txt", "b/f.txt")
			question := jobs.question(id)
			conflict := conflictOf(t, question)
			if conflict.Name != "f.txt" || conflict.Parent != "b" || conflict.RenameTo != "f (copy 1).txt" ||
				conflict.CanMerge || !conflict.CanReplace || conflict.Existing.Size != 3 || conflict.Incoming.IsDir {
				t.Fatalf("conflict = %+v", conflict)
			}
			if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: question.ID, Answer: model.AnswerMerge}); !errors.Is(err, ErrInvalidJobAnswer) {
				t.Fatalf("merging two files: %v", err)
			}
			jobs.answer(id, question, tt.answer, false)
			job := jobs.finished(id)
			if job.State != model.JobStateCompleted || job.Skipped != tt.skipped || job.Progress != 100 || job.Question != nil {
				t.Fatalf("job = %+v", job)
			}
			if got := jobs.read("b/f.txt"); got != tt.taken {
				t.Fatalf("b/f.txt = %q, want %q", got, tt.taken)
			}
			if got := jobs.read("b/f (copy 1).txt"); got != tt.renamed {
				t.Fatalf("b/f (copy 1).txt = %q, want %q", got, tt.renamed)
			}
			// Event watchers, which the SSE stream serves, see the question,
			// and each event of the job is a newer revision.
			var revision uint64
			for event := range events {
				if event.ID != id {
					continue
				}
				if event.Revision <= revision {
					t.Fatalf("revision %d after %d", event.Revision, revision)
				}
				revision = event.Revision
				if event.State == model.JobStateWaiting {
					if event.Question == nil || event.Question.ID != question.ID {
						t.Fatalf("waiting event = %+v", event)
					}
					return
				}
			}
		})
	}
}

func TestAskingCopyOntoItselfMakesACopyWithoutAsking(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/f.txt", "same")
	id := jobs.start(model.JobTypeCopy, "a/f.txt", "a/f.txt")
	if job := jobs.finished(id); job.State != model.JobStateCompleted {
		t.Fatalf("job = %+v", job)
	}
	if got := jobs.read("a/f (copy 1).txt"); got != "same" {
		t.Fatalf("copy = %q", got)
	}
}

func TestAskingMoveMergesFoldersAndKeepsSourcesOfSkippedItems(t *testing.T) {
	for _, tt := range []struct {
		name       string
		nested     model.JobAnswer
		taken      string
		sourceLeft bool
	}{
		{name: "skip keeps the source folder", nested: model.AnswerSkip, taken: "old-x", sourceLeft: true},
		{name: "replace empties and removes it", nested: model.AnswerReplace, taken: "new-x"},
	} {
		t.Run(tt.name, func(t *testing.T) {
			jobs := newAskingJobs(t, nil)
			jobs.write("a/dir/x.txt", "new-x")
			jobs.write("a/dir/y.txt", "y")
			jobs.write("a/dir/sub/z.txt", "z")
			jobs.write("b/dir/x.txt", "old-x")
			id := jobs.start(model.JobTypeMove, "a/dir", "b/dir")
			folder := jobs.question(id)
			if conflict := conflictOf(t, folder); !conflict.CanMerge || !conflict.Incoming.IsDir || !conflict.Existing.IsDir {
				t.Fatalf("folder conflict = %+v", conflict)
			}
			jobs.answer(id, folder, model.AnswerMerge, false)
			file := jobs.question(id)
			if conflict := conflictOf(t, file); conflict.Name != "x.txt" || conflict.Parent != "b/dir" || conflict.CanMerge {
				t.Fatalf("nested conflict = %+v", conflict)
			}
			jobs.answer(id, file, tt.nested, false)
			if job := jobs.finished(id); job.State != model.JobStateCompleted {
				t.Fatalf("job = %+v", job)
			}
			if got := jobs.read("b/dir/x.txt"); got != tt.taken {
				t.Fatalf("b/dir/x.txt = %q, want %q", got, tt.taken)
			}
			if jobs.read("b/dir/y.txt") != "y" || jobs.read("b/dir/sub/z.txt") != "z" {
				t.Fatal("merge did not move the free items")
			}
			if jobs.exists("a/dir/y.txt") || jobs.exists("a/dir/sub") {
				t.Fatal("moved items are still in the source")
			}
			if jobs.exists("a/dir") != tt.sourceLeft || (tt.sourceLeft && jobs.read("a/dir/x.txt") != "new-x") {
				t.Fatalf("source folder left = %v, want %v", jobs.exists("a/dir"), tt.sourceLeft)
			}
		})
	}
}

// flakyFS fails creating the files whose names start with a key of fails,
// the given number of times; a negative count fails for ever.
type flakyFS struct {
	filesystem.FS
	mu    sync.Mutex
	fails map[string]int
	free  uint64
}

func (f *flakyFS) OpenFile(name string, flag int, perm os.FileMode) (afero.File, error) {
	f.mu.Lock()
	for prefix, left := range f.fails {
		if strings.HasPrefix(filepath.Base(name), prefix) && left != 0 && flag&os.O_CREATE != 0 {
			f.fails[prefix] = left - 1
			f.mu.Unlock()
			return nil, &fs.PathError{Op: "open", Path: name, Err: syscall.EACCES}
		}
	}
	f.mu.Unlock()
	return f.FS.OpenFile(name, flag, perm)
}

func (f *flakyFS) FreeSpace(path string) (uint64, error) {
	if f.free == 0 {
		return 0, errors.ErrUnsupported
	}
	return f.free, nil
}

func TestAskingCopyRetriesOrSkipsFailedItems(t *testing.T) {
	jobs := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{"one": 1, "two": -1, "three": -1}})
	jobs.write("a/retry/one", "1")
	id := jobs.start(model.JobTypeCopy, "a/retry", "b/retry")
	failure := jobs.question(id)
	failed, ok := failure.Body.(model.FailedQuestion)
	if !ok || failed.Path != "a/retry/one" || failed.Error != "permission denied" {
		t.Fatalf("question = %#v", failure.Body)
	}
	if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: failure.ID, Answer: model.AnswerReplace}); !errors.Is(err, ErrInvalidJobAnswer) {
		t.Fatalf("replace for a failure: %v", err)
	}
	jobs.answer(id, failure, model.AnswerRetry, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 0 || jobs.read("b/retry/one") != "1" {
		t.Fatalf("retried job = %+v", job)
	}

	// Skipping one failure for the rest skips the other without asking.
	jobs.write("a/skip/two", "2")
	jobs.write("a/skip/three", "3")
	id = jobs.start(model.JobTypeCopy, "a/skip", "b/skip")
	jobs.answer(id, jobs.question(id), model.AnswerSkip, true)
	job := jobs.finished(id)
	if job.State != model.JobStateCompleted || job.Skipped != 2 || job.Progress != 100 {
		t.Fatalf("skipping job = %+v", job)
	}
	if jobs.exists("b/skip/two") || jobs.exists("b/skip/three") || !jobs.exists("b/skip") {
		t.Fatal("skipped items are wrong on disk")
	}
}

func TestAskingCopyWarnsBeforeRunningOutOfSpace(t *testing.T) {
	jobs := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), free: 2})
	jobs.write("a/f.txt", "big")

	id := jobs.start(model.JobTypeCopy, "a/f.txt", "b/f.txt")
	question := jobs.question(id)
	if space, ok := question.Body.(model.NoSpaceQuestion); !ok || space.Needed != 3 || space.Free != 2 {
		t.Fatalf("question = %#v", question.Body)
	}
	if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: "stale", Answer: model.AnswerContinue}); !errors.Is(err, ErrNoSuchQuestion) {
		t.Fatalf("stale question: %v", err)
	}
	jobs.answer(id, question, model.AnswerContinue, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || jobs.read("b/f.txt") != "big" {
		t.Fatalf("continued job = %+v", job)
	}

	// Cancelling releases the waiting worker.
	id = jobs.start(model.JobTypeCopy, "a/f.txt", "b/g.txt")
	question = jobs.question(id)
	if err := jobs.svc.Cancel(context.Background(), id); err != nil {
		t.Fatal(err)
	}
	if job := jobs.finished(id); job.State != model.JobStateCancelled || job.Question != nil || jobs.exists("b/g.txt") {
		t.Fatalf("cancelled job = %+v", job)
	}
	if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: question.ID, Answer: model.AnswerContinue}); !errors.Is(err, ErrNoSuchQuestion) {
		t.Fatalf("answer after cancel: %v", err)
	}
	// The one worker is free again.
	jobs.write("a/small", "")
	if job := jobs.finished(jobs.start(model.JobTypeCopy, "a/small", "b/small")); job.State != model.JobStateCompleted {
		t.Fatalf("next job = %+v", job)
	}
}

func TestUnansweredQuestionFailsTheJob(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.svc.answerTimeout = 20 * time.Millisecond
	jobs.write("a/f.txt", "new")
	jobs.write("b/f.txt", "old")
	id := jobs.start(model.JobTypeMove, "a/f.txt", "b/f.txt")
	question := jobs.question(id)
	job := jobs.finished(id)
	if job.State != model.JobStateFailed || job.Error != "No answer" || job.Question != nil {
		t.Fatalf("job = %+v", job)
	}
	if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: question.ID, Answer: model.AnswerSkip}); !errors.Is(err, ErrNoSuchQuestion) {
		t.Fatalf("answer after timeout: %v", err)
	}
	if jobs.read("a/f.txt") != "new" || jobs.read("b/f.txt") != "old" {
		t.Fatal("an unanswered job changed files")
	}
}

// hidden lists the entries a replace would leave behind in folder.
func (j *askingJobs) hidden(folder string) []string {
	j.t.Helper()
	entries, err := os.ReadDir(filepath.Join(j.root, folder))
	if err != nil {
		j.t.Fatal(err)
	}
	var names []string
	for _, entry := range entries {
		if strings.HasPrefix(entry.Name(), ".boxbox-") {
			names = append(names, entry.Name())
		}
	}
	return names
}

func TestAFailedReplaceKeepsTheOriginal(t *testing.T) {
	t.Run("file", func(t *testing.T) {
		jobs := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{".boxbox-incoming-": -1}})
		jobs.write("a/f.txt", "new")
		jobs.write("b/f.txt", "old")
		id := jobs.start(model.JobTypeMove, "a/f.txt", "b/f.txt")
		jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
		// A same-filesystem move replaces with one rename and writes nothing.
		if job := jobs.finished(id); job.State != model.JobStateCompleted || jobs.read("b/f.txt") != "new" || jobs.exists("a/f.txt") {
			t.Fatalf("moved job = %+v", job)
		}

		jobs.write("a/f.txt", "newer")
		id = jobs.start(model.JobTypeCopy, "a/f.txt", "b/f.txt")
		jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
		failure := jobs.question(id)
		if _, ok := failure.Body.(model.FailedQuestion); !ok {
			t.Fatalf("question = %#v", failure.Body)
		}
		if jobs.read("b/f.txt") != "new" {
			t.Fatal("the original changed before the copy was written")
		}
		jobs.answer(id, failure, model.AnswerSkip, false)
		job := jobs.finished(id)
		if job.State != model.JobStateCompleted || job.Skipped != 1 || job.Progress != 100 {
			t.Fatalf("job = %+v", job)
		}
		if jobs.read("b/f.txt") != "new" || len(jobs.hidden("b")) != 0 {
			t.Fatalf("b/f.txt = %q, hidden = %v", jobs.read("b/f.txt"), jobs.hidden("b"))
		}
	})

	t.Run("folder", func(t *testing.T) {
		jobs := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{"bad": -1}})
		jobs.write("a/dir/x.txt", "new-x")
		jobs.write("a/dir/bad", "bad")
		jobs.write("b/dir/old.txt", "old")
		id := jobs.start(model.JobTypeCopy, "a/dir", "b/dir")
		jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
		if _, ok := jobs.question(id).Body.(model.FailedQuestion); !ok {
			t.Fatal("the failing file did not ask")
		}
		if err := jobs.svc.Cancel(context.Background(), id); err != nil {
			t.Fatal(err)
		}
		if job := jobs.finished(id); job.State != model.JobStateCancelled {
			t.Fatalf("job = %+v", job)
		}
		// Cancel returns before the worker rolls back.
		deadline := time.Now().Add(5 * time.Second)
		for jobs.read("b/dir/old.txt") != "old" && time.Now().Before(deadline) {
			time.Sleep(2 * time.Millisecond)
		}
		if jobs.read("b/dir/old.txt") != "old" || jobs.exists("b/dir/x.txt") || len(jobs.hidden("b")) != 0 {
			t.Fatalf("after a cancelled replace: old = %q, new copied = %v, hidden = %v", jobs.read("b/dir/old.txt"), jobs.exists("b/dir/x.txt"), jobs.hidden("b"))
		}

		// A replace that works removes the old folder only after the new one is in.
		jobs.write("b/dir/old.txt", "old")
		os.Remove(filepath.Join(jobs.root, "a/dir/bad"))
		id = jobs.start(model.JobTypeMove, "a/dir", "b/dir")
		jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
		if job := jobs.finished(id); job.State != model.JobStateCompleted {
			t.Fatalf("job = %+v", job)
		}
		if jobs.read("b/dir/x.txt") != "new-x" || jobs.exists("b/dir/old.txt") || jobs.exists("a/dir") || len(jobs.hidden("b")) != 0 {
			t.Fatal("the folder was not replaced cleanly")
		}
	})
}

func TestReplaceForTheRestKeepsToTheKindsItWasGivenFor(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dir/one", "new-1")
	jobs.write("a/dir/two", "new-2")
	jobs.write("b/dir/one", "old-1")
	jobs.write("b/dir/two/keep", "folder")
	id := jobs.start(model.JobTypeCopy, "a/dir", "b/dir")
	jobs.answer(id, jobs.question(id), model.AnswerMerge, false)
	// The folder's items come in directory order.
	first := jobs.question(id)
	jobs.answer(id, first, model.AnswerReplace, true)
	second := jobs.question(id)
	if conflictOf(t, first).Existing.IsDir == conflictOf(t, second).Existing.IsDir {
		t.Fatalf("Replace for %+v did not ask about %+v", first.Body, second.Body)
	}
	jobs.answer(id, second, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 {
		t.Fatalf("job = %+v", job)
	}
	if conflictOf(t, first).Name == "one" {
		if jobs.read("b/dir/one") != "new-1" || jobs.read("b/dir/two/keep") != "folder" {
			t.Fatal("the file was not replaced, or the folder was")
		}
	} else if jobs.read("b/dir/two") != "new-2" || jobs.read("b/dir/one") != "old-1" {
		t.Fatal("the folder was not replaced, or the file was")
	}
}

func TestTheItemByAnotherPathIsNamedNotReplaced(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/f.txt", "same")
	// Mount b reaches a's file by another path.
	if err := os.Link(filepath.Join(jobs.root, "a/f.txt"), filepath.Join(jobs.root, "b/f.txt")); err != nil {
		t.Fatal(err)
	}
	id := jobs.start(model.JobTypeCopy, "a/f.txt", "b/f.txt")
	if job := jobs.finished(id); job.State != model.JobStateCompleted {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/f (copy 1).txt") != "same" || jobs.read("b/f.txt") != "same" {
		t.Fatal("the copy was not named beside the original")
	}
}

// Root only: two mounts overlap through a bind mount.
func TestTheItemThroughOverlappingMountsIsNamedNotReplaced(t *testing.T) {
	if os.Geteuid() != 0 {
		t.Skip("bind mounts need root")
	}
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dir/f.txt", "same")
	alias := filepath.Join(jobs.root, "b/alias")
	if err := os.Mkdir(alias, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := syscall.Mount(filepath.Join(jobs.root, "a"), alias, "", syscall.MS_BIND, ""); errors.Is(err, syscall.EPERM) {
		t.Skip("bind mounts need CAP_SYS_ADMIN")
	} else if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Unmount(alias, 0) })

	for _, path := range []string{"dir/f.txt", "dir"} {
		id := jobs.start(model.JobTypeCopy, "a/"+path, "b/alias/"+path)
		if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Question != nil {
			t.Fatalf("copy of %s = %+v", path, job)
		}
	}
	if jobs.read("a/dir/f (copy 1).txt") != "same" || jobs.read("a/dir (copy 1)/f.txt") != "same" {
		t.Fatal("the copies were not named beside the originals")
	}
	id := jobs.start(model.JobTypeMove, "a/dir", "b/alias/dir")
	if job := jobs.finished(id); job.State != model.JobStateCompleted || jobs.read("a/dir/f.txt") != "same" {
		t.Fatalf("move onto itself = %+v", job)
	}

	// The folder that holds the item, reached through the alias, cannot be replaced.
	id = jobs.start(model.JobTypeCopy, "a/dir/f.txt", "b/alias/dir")
	question := jobs.question(id)
	if conflict := conflictOf(t, question); conflict.CanReplace {
		t.Fatalf("conflict = %+v", conflict)
	}
	jobs.answer(id, question, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || jobs.read("a/dir/f.txt") != "same" {
		t.Fatalf("skipped job = %+v", job)
	}
}

func TestWaitingJobsDoNotHoldWorkers(t *testing.T) {
	const workers = 2
	jobs := newAskingJobsWithWorkers(t, nil, workers)
	var waiting []string
	for i := range workers {
		name := fmt.Sprintf("f%d", i)
		jobs.write("a/"+name, "new")
		jobs.write("b/"+name, "old")
		id := jobs.start(model.JobTypeCopy, "a/"+name, "b/"+name)
		jobs.question(id)
		waiting = append(waiting, id)
	}
	jobs.write("a/free", "free")
	job, err := jobs.svc.Create(context.Background(), model.JobParams{Type: model.JobTypeCopy, SourcePath: "a/free", DestPath: "b/free"})
	if err != nil {
		t.Fatal(err)
	}
	if job := jobs.finished(job.ID); job.State != model.JobStateCompleted || jobs.read("b/free") != "free" {
		t.Fatalf("job behind the questions = %+v", job)
	}
	for _, id := range waiting {
		jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
		if job := jobs.finished(id); job.State != model.JobStateCompleted {
			t.Fatalf("answered job = %+v", job)
		}
	}
}

func TestStopEndsAWaitingJob(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/f.txt", "new")
	jobs.write("b/f.txt", "old")
	id := jobs.start(model.JobTypeCopy, "a/f.txt", "b/f.txt")
	question := jobs.question(id)
	stopped := make(chan struct{})
	go func() {
		jobs.stop()
		close(stopped)
	}()
	select {
	case <-stopped:
	case <-time.After(5 * time.Second):
		t.Fatal("Stop waited for the question")
	}
	job := jobs.finished(id)
	if job.State != model.JobStateFailed || job.Error != errStopping.Error() || job.Question != nil {
		t.Fatalf("job = %+v", job)
	}
	if _, err := jobs.svc.Answer(context.Background(), id, model.JobAnswerParams{QuestionID: question.ID, Answer: model.AnswerSkip}); !errors.Is(err, ErrNoSuchQuestion) {
		t.Fatalf("answer after stop: %v", err)
	}
	if jobs.read("b/f.txt") != "old" {
		t.Fatal("a stopped job changed files")
	}
}

func TestASkippedPartialCopyCountsItsBytesOnce(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	job := &model.Job{ID: "partial", State: model.JobStateRunning}
	transfer := &askingTransfer{s: jobs.svc, ctx: context.Background(), job: job, counter: &byteCounter{s: jobs.svc, job: job, total: 10}}
	transfer.policy.skipFailures = true
	transfer.counter.add(2)
	// Three of the item's five bytes were written before the step failed.
	ok, err := transfer.attempt("f", 5, func() error {
		transfer.counter.add(3)
		return syscall.EIO
	})
	if ok || err != nil || transfer.counter.done != 7 || job.Progress != 70 {
		t.Fatalf("attempt = %v, %v; done = %d, progress = %d", ok, err, transfer.counter.done, job.Progress)
	}
}

// swapForLink moves the folder at path aside and puts a link to target there.
func (j *askingJobs) swapForLink(path, target string) {
	j.t.Helper()
	full := filepath.Join(j.root, path)
	if err := os.Rename(full, full+"-real"); err != nil {
		j.t.Fatal(err)
	}
	if err := os.Symlink(filepath.Join(j.root, target), full); err != nil {
		j.t.Fatal(err)
	}
}

func TestAnAnswerAfterAFolderBecameALinkStaysInsideTheMount(t *testing.T) {
	for _, tt := range []struct {
		name, source, destination, swap string
		answer                          model.JobAnswer
	}{
		{name: "rename", source: "a/f.txt", destination: "b/sub/f.txt", swap: "b/sub", answer: model.AnswerRename},
		{name: "replace", source: "a/f.txt", destination: "b/sub/f.txt", swap: "b/sub", answer: model.AnswerReplace},
		{name: "merge", source: "a/sub", destination: "b/sub", swap: "b/sub", answer: model.AnswerMerge},
	} {
		t.Run(tt.name, func(t *testing.T) {
			jobs := newAskingJobs(t, nil)
			jobs.write("a/f.txt", "new")
			jobs.write("a/sub/f.txt", "new")
			jobs.write("b/sub/f.txt", "old")
			if err := os.Mkdir(filepath.Join(jobs.root, "outside"), 0o755); err != nil {
				t.Fatal(err)
			}
			id := jobs.start(model.JobTypeCopy, tt.source, tt.destination)
			question := jobs.question(id)
			// While the question waits, the destination's folder becomes a link out of the mount.
			jobs.swapForLink(tt.swap, "outside")
			jobs.answer(id, question, tt.answer, false)
			failure := jobs.question(id)
			if _, ok := failure.Body.(model.FailedQuestion); !ok {
				t.Fatalf("question = %#v", failure.Body)
			}
			jobs.answer(id, failure, model.AnswerSkip, false)
			if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 {
				t.Fatalf("job = %+v", job)
			}
			if entries, err := os.ReadDir(filepath.Join(jobs.root, "outside")); err != nil || len(entries) != 0 {
				t.Fatalf("outside the mount: %v, %v", entries, err)
			}
			if jobs.read("b/sub-real/f.txt") != "old" {
				t.Fatal("the original changed")
			}
		})
	}
}

func TestAskingCopyOntoALinkReplacesTheLink(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/f.txt", "new")
	jobs.write("b/valuable.txt", "precious")
	if err := os.Symlink("valuable.txt", filepath.Join(jobs.root, "b/link.txt")); err != nil {
		t.Fatal(err)
	}
	id := jobs.start(model.JobTypeCopy, "a/f.txt", "b/link.txt")
	question := jobs.question(id)
	if conflict := conflictOf(t, question); conflict.Name != "link.txt" || !conflict.CanReplace {
		t.Fatalf("conflict = %+v", conflict)
	}
	jobs.answer(id, question, model.AnswerReplace, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted {
		t.Fatalf("job = %+v", job)
	}
	info, err := os.Lstat(filepath.Join(jobs.root, "b/link.txt"))
	if err != nil || !info.Mode().IsRegular() || jobs.read("b/link.txt") != "new" {
		t.Fatalf("b/link.txt = %v, %v", info, err)
	}
	if jobs.read("b/valuable.txt") != "precious" {
		t.Fatal("the link's target was replaced")
	}
}

// chmod sets a test folder's mode and restores it for cleanup.
func (j *askingJobs) chmod(path string, mode os.FileMode) {
	j.t.Helper()
	full := filepath.Join(j.root, path)
	if err := os.Chmod(full, mode); err != nil {
		j.t.Fatal(err)
	}
	j.t.Cleanup(func() { _ = os.Chmod(full, 0o755) })
}

func TestAnUnreadableFolderAsksWhenItsTurnComes(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root reads every folder")
	}
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dir/ok.txt", "ok")
	jobs.write("a/dir/locked/x.txt", "x")
	jobs.chmod("a/dir/locked", 0o300)
	// The copy takes the mode the folder had when the job read it.
	t.Cleanup(func() { _ = os.Chmod(filepath.Join(jobs.root, "b/dir/locked"), 0o755) })
	id := jobs.start(model.JobTypeCopy, "a/dir", "b/dir")
	failure := jobs.question(id)
	if failed, ok := failure.Body.(model.FailedQuestion); !ok || failed.Path != "a/dir/locked" || failed.Error != "permission denied" {
		t.Fatalf("question = %#v", failure.Body)
	}
	jobs.chmod("a/dir/locked", 0o755)
	jobs.answer(id, failure, model.AnswerRetry, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 0 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/dir/ok.txt") != "ok" || jobs.read("b/dir/locked/x.txt") != "x" {
		t.Fatal("the folders were not copied")
	}
}

func TestARetriedFolderThatBecameALinkIsNotFollowed(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root reads every folder")
	}
	jobs := newAskingJobs(t, nil)
	jobs.write("a/dir/ok.txt", "ok")
	jobs.write("a/dir/locked/x.txt", "x")
	jobs.write("outside/secret.txt", "secret")
	jobs.chmod("a/dir/locked", 0o300)
	t.Cleanup(func() {
		_ = os.Chmod(filepath.Join(jobs.root, "a/dir/locked-real"), 0o755)
		_ = os.Chmod(filepath.Join(jobs.root, "b/dir/locked"), 0o755)
	})
	id := jobs.start(model.JobTypeCopy, "a/dir", "b/dir")
	failure := jobs.question(id)
	// While the question waits, the unreadable folder becomes a link out of the mount.
	jobs.swapForLink("a/dir/locked", "outside")
	jobs.answer(id, failure, model.AnswerRetry, false)
	again := jobs.question(id)
	if failed, ok := again.Body.(model.FailedQuestion); !ok || failed.Path != "a/dir/locked" || failed.Error != errFolderChanged.Error() {
		t.Fatalf("question = %#v", again.Body)
	}
	jobs.answer(id, again, model.AnswerSkip, false)
	if job := jobs.finished(id); job.State != model.JobStateCompleted || job.Skipped != 1 || job.BytesTotal != 2 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/dir/ok.txt") != "ok" || jobs.exists("b/dir/locked/secret.txt") {
		t.Fatal("the copy is wrong")
	}
}

// statFaultFS fails reading the metadata of the entries in fails, in a
// folder listing or by Lstat, the given number of times.
type statFaultFS struct {
	filesystem.FS
	mu    sync.Mutex
	fails map[string]int
}

func (f *statFaultFS) fail(name string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.fails[name] == 0 {
		return nil
	}
	f.fails[name]--
	return &fs.PathError{Op: "lstat", Path: name, Err: syscall.EIO}
}

func (f *statFaultFS) Lstat(name string) (fs.FileInfo, error) {
	if err := f.fail(name); err != nil {
		return nil, err
	}
	return f.FS.Lstat(name)
}

func (f *statFaultFS) ReadDirLimit(name string, limit int) ([]fs.DirEntry, bool, error) {
	entries, truncated, err := f.FS.ReadDirLimit(name, limit)
	for index, entry := range entries {
		entries[index] = faultyEntry{DirEntry: entry, fs: f, path: filepath.Join(name, entry.Name())}
	}
	return entries, truncated, err
}

type faultyEntry struct {
	fs.DirEntry
	fs   *statFaultFS
	path string
}

func (e faultyEntry) Info() (fs.FileInfo, error) {
	if err := e.fs.fail(e.path); err != nil {
		return nil, err
	}
	return e.DirEntry.Info()
}

func TestAnEntryWithUnreadableMetadataAsksWhenItsTurnComes(t *testing.T) {
	faults := &statFaultFS{FS: filesystem.NewOsFS()}
	jobs := newAskingJobs(t, faults)
	jobs.write("a/dir/ok.txt", "ok")
	jobs.write("a/dir/bad/x.txt", "xyz")
	// The walk and the first try fail; the retry reads the folder and its tree.
	resolved, err := filepath.EvalSymlinks(jobs.root)
	if err != nil {
		t.Fatal(err)
	}
	faults.mu.Lock()
	faults.fails = map[string]int{filepath.Join(resolved, "a/dir/bad"): 2}
	faults.mu.Unlock()
	id := jobs.start(model.JobTypeCopy, "a/dir", "b/dir")
	failure := jobs.question(id)
	if failed, ok := failure.Body.(model.FailedQuestion); !ok || failed.Path != "a/dir/bad" || failed.Error != "input/output error" {
		t.Fatalf("question = %#v", failure.Body)
	}
	jobs.answer(id, failure, model.AnswerRetry, false)
	job := jobs.finished(id)
	if job.State != model.JobStateCompleted || job.Skipped != 0 || job.BytesTotal != 5 || job.Progress != 100 {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/dir/ok.txt") != "ok" || jobs.read("b/dir/bad/x.txt") != "xyz" {
		t.Fatal("the items were not copied")
	}
}

func TestAskingCopyOfAReadOnlyFolder(t *testing.T) {
	jobs := newAskingJobs(t, nil)
	jobs.write("a/ro/sub/x.txt", "x")
	jobs.chmod("a/ro/sub", 0o555)
	jobs.chmod("a/ro", 0o555)
	t.Cleanup(func() {
		_ = os.Chmod(filepath.Join(jobs.root, "b/ro"), 0o755)
		_ = os.Chmod(filepath.Join(jobs.root, "b/ro/sub"), 0o755)
	})
	id := jobs.start(model.JobTypeCopy, "a/ro", "b/ro")
	if job := jobs.finished(id); job.State != model.JobStateCompleted {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/ro/sub/x.txt") != "x" {
		t.Fatal("the file was not copied")
	}
	for _, folder := range []string{"b/ro", "b/ro/sub"} {
		if info, err := os.Stat(filepath.Join(jobs.root, folder)); err != nil || info.Mode().Perm() != 0o555 {
			t.Fatalf("%s = %v, %v", folder, info, err)
		}
	}
}

func TestASkippedReplaceKeepsTheOldEntryWhenItsNameIsTaken(t *testing.T) {
	jobs := newAskingJobs(t, &flakyFS{FS: filesystem.NewOsFS(), fails: map[string]int{"bad": -1}})
	jobs.write("a/bad", "new")
	jobs.write("b/bad/old.txt", "old")
	id := jobs.start(model.JobTypeCopy, "a/bad", "b/bad")
	jobs.answer(id, jobs.question(id), model.AnswerReplace, false)
	failure := jobs.question(id)
	if _, ok := failure.Body.(model.FailedQuestion); !ok {
		t.Fatalf("question = %#v", failure.Body)
	}
	// Another writer takes the name while the failure waits.
	jobs.write("b/bad", "other")
	jobs.answer(id, failure, model.AnswerSkip, false)
	job := jobs.finished(id)
	if job.State != model.JobStateFailed || !strings.Contains(job.Error, "b/bad (old 1)") {
		t.Fatalf("job = %+v", job)
	}
	if jobs.read("b/bad") != "other" || jobs.read("b/bad (old 1)/old.txt") != "old" || len(jobs.hidden("b")) != 0 {
		t.Fatalf("b/bad = %q, kept = %q, hidden = %v", jobs.read("b/bad"), jobs.read("b/bad (old 1)/old.txt"), jobs.hidden("b"))
	}
}

func TestAskingJobsPastTheLimitStayPending(t *testing.T) {
	for _, tt := range []struct {
		name            string
		perOwner, inAll int
	}{
		{name: "per owner", perOwner: 1, inAll: askingJobsInAll},
		{name: "in all", perOwner: askingJobsPerOwner, inAll: 1},
	} {
		t.Run(tt.name, func(t *testing.T) {
			jobs := newAskingJobsWithWorkers(t, nil, 2)
			jobs.svc.asking.perOwner, jobs.svc.asking.inAll = tt.perOwner, tt.inAll
			for _, name := range []string{"one", "two"} {
				jobs.write("a/"+name, "new")
				jobs.write("b/"+name, "old")
			}
			first := jobs.start(model.JobTypeCopy, "a/one", "b/one")
			question := jobs.question(first)
			second := jobs.start(model.JobTypeCopy, "a/two", "b/two")
			// A job that does not ask is not held back.
			jobs.write("a/free", "free")
			free, err := jobs.svc.Create(context.Background(), model.JobParams{Type: model.JobTypeCopy, SourcePath: "a/free", DestPath: "b/free"})
			if err != nil {
				t.Fatal(err)
			}
			if job := jobs.finished(free.ID); job.State != model.JobStateCompleted {
				t.Fatalf("free job = %+v", job)
			}
			if job, _ := jobs.svc.Get(context.Background(), second); job.State != model.JobStatePending {
				t.Fatalf("second job = %+v", job)
			}
			jobs.answer(first, question, model.AnswerSkip, false)
			jobs.answer(second, jobs.question(second), model.AnswerSkip, false)
			if job := jobs.finished(second); job.State != model.JobStateCompleted {
				t.Fatalf("second job = %+v", job)
			}
		})
	}
}
