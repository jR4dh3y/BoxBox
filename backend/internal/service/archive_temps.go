package service

import (
	"errors"
	"io/fs"
	"sync"

	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// ErrArchiveUnfinished refuses to read an archive a compress job is still
// writing: it would end early or hold a broken ZIP.
var ErrArchiveUnfinished = errors.New("the archive is still being written")

// ArchiveTemps holds the paths and identities of the archives compress jobs are still
// writing, so no ZIP, from a job, a download or a share, takes in an unfinished
// one. Names carry a UUID, so one set can serve every account on the host.
type ArchiveTemps struct {
	mu    sync.RWMutex
	paths map[string]fs.FileInfo
}

// NewArchiveTemps returns an empty set for the job, file and share services to share.
func NewArchiveTemps() *ArchiveTemps {
	return &ArchiveTemps{}
}

// Reserve the path before creation, then pin the identity before writing.
func (t *ArchiveTemps) add(path string, info fs.FileInfo) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.paths == nil {
		t.paths = make(map[string]fs.FileInfo)
	}
	t.paths[path] = info
}

func (t *ArchiveTemps) remove(path string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	delete(t.paths, path)
}

func (t *ArchiveTemps) active() bool {
	if t == nil {
		return false
	}
	t.mu.RLock()
	defer t.mu.RUnlock()
	return len(t.paths) != 0
}

// Folder renames and hard links can expose the same file under another path.
func (t *ArchiveTemps) live(path string, info fs.FileInfo) bool {
	if t == nil {
		return false
	}
	t.mu.RLock()
	defer t.mu.RUnlock()
	if _, ok := t.paths[path]; ok {
		return true
	}
	for _, writing := range t.paths {
		if writing != nil && filesystem.SameFile(writing, info) {
			return true
		}
	}
	return false
}

func (t *ArchiveTemps) refuseOpen(opened fs.File, path string) error {
	if !t.active() {
		return nil
	}
	info, err := opened.Stat()
	if err != nil {
		return err
	}
	if t.live(path, info) {
		return ErrArchiveUnfinished
	}
	if at, _, ok := openFilePath(opened); ok && at != path && t.live(at, info) {
		return ErrArchiveUnfinished
	}
	return nil
}
