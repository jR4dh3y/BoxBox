package filesystem

import (
	"io/fs"
	"os"
	"uuid"

	"github.com/spf13/afero"
)

type fileOps interface {
	Lstat(string) (fs.FileInfo, error)
	OpenFile(string, int, fs.FileMode) (afero.File, error)
	ChmodFile(afero.File, fs.FileMode) error
	Remove(string) error
	Rename(string, string) error
}

// ReplaceFile writes content beside path and renames it over path, so a reader sees the old
// file or the new one, never a part.
func ReplaceFile(fsys fileOps, path string, content []byte, previous fs.FileInfo) error {
	perm := fs.FileMode(0o644)
	if previous != nil {
		perm = previous.Mode().Perm()
	}
	temporary := path + ".saving." + uuid.New().String()
	file, err := fsys.OpenFile(temporary, os.O_WRONLY|os.O_CREATE|os.O_EXCL, perm)
	if err != nil {
		return err
	}
	complete := false
	defer func() {
		_ = file.Close()
		if !complete {
			_ = fsys.Remove(temporary)
		}
	}()
	if _, err := file.Write(content); err != nil {
		return err
	}
	// Creation honors umask. An existing file may also be writable by its group.
	if previous != nil {
		if err := fsys.ChmodFile(file, perm); err != nil {
			return err
		}
	}
	if err := file.Close(); err != nil {
		return err
	}
	if err := fsys.Rename(temporary, path); err != nil {
		return err
	}
	complete = true
	return nil
}
