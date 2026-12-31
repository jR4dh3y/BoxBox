//go:build linux

package filesystem

import (
	"os"

	"golang.org/x/sys/unix"
)

func addWatchOS(inotify *os.File, dir string, mask uint32) (int, error) {
	raw, err := inotify.SyscallConn()
	if err != nil {
		return 0, err
	}
	var wd int
	var addErr error
	// Control keeps the descriptor's blocking mode, which Fd would change.
	if err := raw.Control(func(fd uintptr) {
		wd, addErr = unix.InotifyAddWatch(int(fd), dir, mask|unix.IN_ONLYDIR|unix.IN_DONT_FOLLOW)
	}); err != nil {
		return 0, err
	}
	if addErr != nil {
		return 0, &os.PathError{Op: "inotify_add_watch", Path: dir, Err: addErr}
	}
	return wd, nil
}

func filesystemTypeOS(path string) (int64, error) {
	var stats unix.Statfs_t
	if err := unix.Statfs(path, &stats); err != nil {
		return 0, err
	}
	return int64(stats.Type), nil
}
