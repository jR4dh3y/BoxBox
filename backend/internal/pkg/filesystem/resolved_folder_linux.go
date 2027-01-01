package filesystem

import (
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"strconv"

	"golang.org/x/sys/unix"
)

// Resolve the entire path in one lookup. O_PATH allows execute-only ancestors.
func openResolvedFolder(dir string) (*os.Root, error) {
	if !filepath.IsAbs(dir) {
		return nil, ErrInvalidPath
	}
	fd, err := unix.Openat2(unix.AT_FDCWD, dir, &unix.OpenHow{
		Flags:   unix.O_PATH | unix.O_DIRECTORY | unix.O_CLOEXEC,
		Resolve: unix.RESOLVE_NO_SYMLINKS,
	})
	if errors.Is(err, unix.ENOSYS) || errors.Is(err, unix.EPERM) {
		return walkResolvedFolder(dir)
	}
	if errors.Is(err, unix.ELOOP) {
		return nil, fs.ErrPermission
	}
	if err != nil {
		return nil, err
	}
	defer unix.Close(fd)
	root, err := os.OpenRoot("/proc/self/fd/" + strconv.Itoa(fd))
	if errors.Is(err, fs.ErrNotExist) {
		return walkResolvedFolder(dir)
	}
	return root, err
}
