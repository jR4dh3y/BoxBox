package filesystem

import (
	"errors"
	"os"
	"path/filepath"

	"github.com/spf13/afero"
)

// Watching is implemented by filesystems that can watch folders for the
// catalog: this process's own disk, and a NAS worker's, which watches as its
// account so the kernel checks that account's rights.
type Watching interface {
	// AddWatch adds dir to the inotify instance and returns the watch descriptor.
	AddWatch(inotify *os.File, dir string, mask uint32) (int, error)
	// FilesystemType returns statfs's f_type for the filesystem holding path.
	FilesystemType(path string) (int64, error)
}

func (a *AferoFS) AddWatch(inotify *os.File, dir string, mask uint32) (int, error) {
	if err := validateFilesystemPath(dir); err != nil {
		return 0, err
	}
	if _, ok := a.fs.(*afero.OsFs); !ok {
		return 0, errors.ErrUnsupported
	}
	return addWatchOS(inotify, filepath.Clean("/"+dir), mask)
}

func (a *AferoFS) FilesystemType(path string) (int64, error) {
	if err := validateFilesystemPath(path); err != nil {
		return 0, err
	}
	if _, ok := a.fs.(*afero.OsFs); !ok {
		return 0, errors.ErrUnsupported
	}
	return filesystemTypeOS(filepath.Clean("/" + path))
}
