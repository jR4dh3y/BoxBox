//go:build linux

package filesystem

import (
	"os"
	"strconv"

	"golang.org/x/sys/unix"
)

// chmodOSFile changes the mode of the inode file refers to. fchmod refuses a descriptor
// opened with O_PATH, so that one is changed through its /proc link, which names the
// inode itself and resolves no path.
func chmodOSFile(file *os.File, mode os.FileMode) error {
	raw, err := file.SyscallConn()
	if err != nil {
		return err
	}
	pathOnly := false
	var chmodErr error
	if err := raw.Control(func(fd uintptr) {
		flags, err := unix.FcntlInt(fd, unix.F_GETFL, 0)
		if err != nil || flags&unix.O_PATH == 0 {
			chmodErr = err
			return
		}
		pathOnly = true
		chmodErr = os.Chmod("/proc/self/fd/"+strconv.FormatUint(uint64(fd), 10), mode)
	}); err != nil {
		return err
	}
	if pathOnly || chmodErr != nil {
		return chmodErr
	}
	return file.Chmod(mode)
}
