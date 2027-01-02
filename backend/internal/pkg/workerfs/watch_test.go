//go:build linux

package workerfs

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/watch"
)

// The worker adds the watch on the API's inotify instance; the events still
// arrive in the API process, after the worker connection is gone.
func TestWorkerAddsWatchesTheAPIReads(t *testing.T) {
	client, _ := startWorker(t)
	dir := t.TempDir()
	notify, err := watch.New()
	if err != nil {
		t.Fatal(err)
	}
	events := make(chan watch.Event, 16)
	done := make(chan struct{})
	go func() {
		defer close(done)
		_ = notify.Run(func(batch []watch.Event) {
			for _, e := range batch {
				events <- e
			}
		})
	}()
	defer func() {
		_ = notify.Close()
		<-done
		notify.Release()
	}()
	wd, err := client.AddWatch(notify.File(), dir, watch.Mask)
	if err != nil || wd <= 0 {
		t.Fatalf("add watch: %d %v", wd, err)
	}
	if kind, err := client.FilesystemType(dir); err != nil || kind == 0 {
		t.Fatalf("filesystem type: %x %v", kind, err)
	}
	if _, err := client.AddWatch(notify.File(), filepath.Join(dir, "missing"), watch.Mask); err == nil {
		t.Fatal("a watch on a missing folder was added")
	}
	_ = client.Close()
	if err := os.WriteFile(filepath.Join(dir, "new.txt"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	select {
	case e := <-events:
		if e.Watch != wd || e.Name != "new.txt" || e.Mask&watch.Create == 0 {
			t.Fatalf("event: %+v", e)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("no event from a watch the worker added")
	}
}
