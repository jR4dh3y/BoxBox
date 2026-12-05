// docker-storage prepares BoxBox's managed directories before the entrypoint drops privileges.
package main

import (
	"crypto/rand"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"math"
	"os"
	"strconv"
	"syscall"

	"golang.org/x/sys/unix"
)

const ownerMarker = ".boxbox-owner"

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "boxbox:", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	if len(args) != 4 {
		return errors.New("usage: docker-storage PUID PGID DATA_DIR TMP_DIR")
	}
	uid, err := parseID("PUID", args[0])
	if err != nil {
		return err
	}
	gid, err := parseID("PGID", args[1])
	if err != nil {
		return err
	}
	for i, dir := range args[2:] {
		// Only the administrator-configured data directory may be a link.
		if err := repairOwnership(dir, uid, gid, i == 0); err != nil {
			return fmt.Errorf("prepare ownership of %q: %w", dir, err)
		}
	}
	return nil
}

func parseID(name, value string) (uint32, error) {
	id, err := strconv.ParseUint(value, 10, 32)
	// Lchown takes int, which Go only guarantees to hold 32-bit values.
	if err != nil || id == 0 || id > math.MaxInt32 {
		return 0, fmt.Errorf("%s must be an integer from 1 to %d, got %q", name, math.MaxInt32, value)
	}
	return uint32(id), nil
}

func repairOwnership(dir string, uid, gid uint32, followLink bool) error {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	// Open the target of the configured path once. All privileged work below
	// stays under that directory even if an entry changes during the walk.
	root, err := openStorageRoot(dir, followLink)
	if err != nil {
		return err
	}
	defer root.Close()
	info, err := root.Stat(".")
	if err != nil {
		return err
	}
	filesystemRoot, err := os.Stat("/")
	if err != nil {
		return err
	}
	if os.SameFile(info, filesystemRoot) {
		return errors.New("use a dedicated directory instead of the filesystem root")
	}
	owner := fmt.Sprintf("%d:%d\n", uid, gid)
	stat := info.Sys().(*syscall.Stat_t)
	if stat.Uid == uid && stat.Gid == gid && markerMatches(root, owner) {
		return nil
	}
	// Invalidate an old marker before touching ownership. A partial walk can
	// leave the directory itself with the requested owner.
	if err := root.Remove(ownerMarker); err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	// Lchown takes int IDs. CodeQL needs the constant bound next to the
	// conversion, so restate parseID's range here.
	if uid > math.MaxInt32 || gid > math.MaxInt32 {
		return fmt.Errorf("PUID or PGID exceeds the largest int ID of %d", math.MaxInt32)
	}
	chownUID, chownGID := int(uid), int(gid)
	err = fs.WalkDir(root.FS(), ".", func(path string, _ fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		return root.Lchown(path, chownUID, chownGID)
	})
	if err != nil {
		return err
	}
	return writeMarker(root, owner)
}

func openStorageRoot(dir string, followLink bool) (*os.Root, error) {
	if followLink {
		return os.OpenRoot(dir)
	}
	fd, err := unix.Open(dir, unix.O_PATH|unix.O_DIRECTORY|unix.O_NOFOLLOW|unix.O_CLOEXEC, 0)
	if err != nil {
		return nil, err
	}
	defer unix.Close(fd)
	return os.OpenRoot(fmt.Sprintf("/proc/self/fd/%d", fd))
}

func markerMatches(root *os.Root, owner string) bool {
	// O_PATH pins the entry without opening it for I/O. Read regular files
	// only, through the pinned descriptor so a replacement cannot redirect it.
	entry, err := root.OpenFile(ownerMarker, unix.O_PATH, 0)
	if err != nil {
		return false
	}
	defer entry.Close()
	info, err := entry.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Size() != int64(len(owner)) {
		return false
	}
	file, err := os.Open(fmt.Sprintf("/proc/self/fd/%d", entry.Fd()))
	if err != nil {
		return false
	}
	defer file.Close()
	contents, err := io.ReadAll(io.LimitReader(file, int64(len(owner)+1)))
	return err == nil && string(contents) == owner
}

func writeMarker(root *os.Root, owner string) error {
	name := ownerMarker + "-" + rand.Text()
	file, err := root.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o644)
	if err != nil {
		return err
	}
	defer root.Remove(name)
	_, writeErr := file.WriteString(owner)
	if err := errors.Join(writeErr, file.Close()); err != nil {
		return err
	}
	return root.Rename(name, ownerMarker)
}
