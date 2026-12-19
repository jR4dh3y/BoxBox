//go:build linux

package service

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"syscall"

	"golang.org/x/sys/unix"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// modesEditable: Linux alone gets permission editing, as in the desktop app. Elsewhere
// chmod maps few or none of the bits.
const modesEditable = true

const (
	// openEntryFlags opens the entry itself to read it: never a link's target, never
	// waiting on a FIFO.
	openEntryFlags = os.O_RDONLY | syscall.O_NOFOLLOW | syscall.O_NONBLOCK
	// chmodEntryFlags names the entry itself without opening it: no read permission is
	// needed, a FIFO or device is never opened, and a final link is the link.
	chmodEntryFlags = unix.O_PATH | unix.O_NOFOLLOW
)

// specialModeBits are kept on every change: a client never sets or clears them.
const specialModeBits = fs.ModeSetuid | fs.ModeSetgid | fs.ModeSticky

// permissions describes an item's mode for Properties and whether this server may change it.
func (s *fileService) permissions(mount *model.MountPoint, path, fsPath string, info fs.FileInfo) *model.ItemPermissions {
	runnable := info.IsDir() || info.Mode().IsRegular() && s.runnable(mount, fsPath, info)
	lock := s.permissionLock(path, info)
	return &model.ItemPermissions{Mode: uint32(info.Mode().Perm()), Runnable: runnable, Editable: lock == "", Locked: lock}
}

// permissionLock is empty when the change may succeed. Where the owner or the acting uid is
// unknown, the change is offered and the kernel decides.
func (s *fileService) permissionLock(path string, info fs.FileInfo) model.PermissionLock {
	if info.Mode()&fs.ModeSymlink != 0 {
		return model.PermissionLockSymlink
	}
	if _, _, err := s.mounts.resolve(path, writeEntry); err != nil {
		return model.PermissionLockReadOnly
	}
	if owner, ok := owners(info); ok && s.actingUID != nil && *s.actingUID != 0 && *s.actingUID != owner.UID {
		return model.PermissionLockNotOwner
	}
	return ""
}

var elfMagic = [4]byte{0x7f, 'E', 'L', 'F'}

// runnable reports whether execute means something for a regular file: it is marked so
// already, or it starts like a script (#!) or a program (ELF).
func (s *fileService) runnable(mount *model.MountPoint, fsPath string, info fs.FileInfo) bool {
	if info.Mode()&0o111 != 0 {
		return true
	}
	file, err := s.fs.OpenFile(fsPath, openEntryFlags, 0)
	if err != nil {
		return false
	}
	defer file.Close()
	if verifyOpenFileWithinMount(s.fs, mount, file) != nil {
		return false
	}
	var head [4]byte
	if _, err := io.ReadFull(file, head[:]); err != nil {
		return false
	}
	return bytes.HasPrefix(head[:], []byte("#!")) || head == elfMagic
}

// changeMode gives the entry at fsPath, a resolved path, which info describes from an Lstat,
// the permission bits perm and keeps its set-id and sticky bits; it returns the entry's mode
// afterwards. The change goes through a descriptor that names the entry without following a
// final link and is still the kind of entry the Lstat saw. The descriptor must be at fsPath
// itself, so no link swapped in above the entry, perhaps into a read-only mount, is followed,
// and fsPath must still be writable.
func changeMode(fsys filesystem.FS, mounts *mounts, fsPath string, info fs.FileInfo, perm fs.FileMode) (fs.FileMode, error) {
	if info.Mode()&fs.ModeSymlink != 0 {
		return 0, ErrLinkMode
	}
	file, err := fsys.OpenFile(fsPath, chmodEntryFlags, 0)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return 0, ErrPathNotFound
		}
		return 0, err
	}
	defer file.Close()
	opened, err := file.Stat()
	if err != nil {
		return 0, err
	}
	switch {
	case opened.Mode()&fs.ModeSymlink != 0:
		return 0, ErrLinkMode
	// Another kind of entry took the name after the Lstat.
	case opened.Mode().Type() != info.Mode().Type():
		return 0, ErrPathNotFound
	}
	if at, ok := openFilePath(file); ok && at != fsPath {
		return 0, ErrPermissionDenied
	}
	if err := mounts.requireWritablePath(fsPath, false); err != nil {
		return 0, err
	}
	special := opened.Mode() & specialModeBits
	if err := fsys.ChmodFile(file, perm|special); err != nil {
		return 0, modeError(err)
	}
	after, err := file.Stat()
	if err != nil {
		return 0, err
	}
	// The kernel clears set-group-ID without an error for a caller outside the item's group
	// and without CAP_FSETID. Putting the old bits back restores the rest of the mode.
	if special&fs.ModeSetgid != 0 && after.Mode()&fs.ModeSetgid == 0 {
		_ = fsys.ChmodFile(file, opened.Mode().Perm()|special)
		return 0, ErrSharedGroupCleared
	}
	return after.Mode(), nil
}

func modeError(err error) error {
	switch {
	// Not the owner, or an immutable or append-only item.
	case errors.Is(err, syscall.EPERM):
		return fmt.Errorf("%w: %w", ErrModeRefused, err)
	// A mount the kernel holds read-only though BoxBox has it as writable.
	case errors.Is(err, syscall.EROFS):
		return fmt.Errorf("%w: %w", ErrReadOnlyFilesystem, err)
	}
	return err
}
