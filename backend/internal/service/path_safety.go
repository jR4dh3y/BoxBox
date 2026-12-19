package service

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	boxfs "github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func resolveExistingPathWithinMount(fsys boxfs.FS, mount *model.MountPoint, path string) (string, error) {
	root, err := fsys.EvalSymlinks(mount.Path)
	if err != nil {
		return "", err
	}
	resolved, err := fsys.EvalSymlinks(path)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return "", ErrPathNotFound
		}
		return "", err
	}
	if !pathWithinRoot(root, resolved) {
		return "", ErrPermissionDenied
	}
	return resolved, nil
}

// resolveEntryWithinMount resolves symlinks in the parent of path but not in its
// final element, so the result names the entry itself, which may be a symlink.
func resolveEntryWithinMount(fsys boxfs.FS, mount *model.MountPoint, path string) (string, error) {
	root, err := fsys.EvalSymlinks(mount.Path)
	if err != nil {
		return "", err
	}
	// A job revalidates the mount root by its resolved path, not mount.Path.
	if clean := filepath.Clean(path); clean == filepath.Clean(mount.Path) || clean == root {
		return root, nil
	}
	parent, err := fsys.EvalSymlinks(filepath.Dir(path))
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return "", ErrPathNotFound
		}
		return "", err
	}
	if !pathWithinRoot(root, parent) {
		return "", ErrPermissionDenied
	}
	return filepath.Join(parent, filepath.Base(path)), nil
}

func resolveWritablePathWithinMount(fsys boxfs.FS, mount *model.MountPoint, path string) (string, error) {
	root, err := fsys.EvalSymlinks(mount.Path)
	if err != nil {
		return "", err
	}

	existing := path
	for {
		resolved, resolveErr := fsys.EvalSymlinks(existing)
		if resolveErr == nil {
			if !pathWithinRoot(root, resolved) {
				return "", ErrPermissionDenied
			}
			relative, relErr := filepath.Rel(existing, path)
			if relErr != nil {
				return "", relErr
			}
			return filepath.Join(resolved, relative), nil
		}
		if !errors.Is(resolveErr, fs.ErrNotExist) {
			return "", resolveErr
		}
		parent := filepath.Dir(existing)
		if parent == existing {
			return "", fmt.Errorf("no existing parent for %q", path)
		}
		existing = parent
	}
}

// resolveWritableEntryWithinMount is resolveWritablePathWithinMount for the
// entry itself: symlinks in the parent are resolved, a final one is not.
func resolveWritableEntryWithinMount(fsys boxfs.FS, mount *model.MountPoint, path string) (string, error) {
	root, err := fsys.EvalSymlinks(mount.Path)
	if err != nil {
		return "", err
	}
	if clean := filepath.Clean(path); clean == filepath.Clean(mount.Path) || clean == root {
		return root, nil
	}
	parent, err := resolveWritablePathWithinMount(fsys, mount, filepath.Dir(path))
	if err != nil {
		return "", err
	}
	return filepath.Join(parent, filepath.Base(path)), nil
}

func pathWithinRoot(root, candidate string) bool {
	relative, err := filepath.Rel(filepath.Clean(root), filepath.Clean(candidate))
	return err == nil && relative != ".." &&
		!filepath.IsAbs(relative) &&
		!startsWithParent(relative)
}

func startsWithParent(path string) bool {
	return path == ".." || len(path) > 3 && path[:3] == ".."+string(filepath.Separator)
}

func verifyOpenFileWithinMount(fsys boxfs.FS, mount *model.MountPoint, opened any) error {
	root, err := fsys.EvalSymlinks(mount.Path)
	if err != nil {
		return err
	}
	return verifyOpenFileWithinRoot(fsys, root, opened)
}

func verifyOpenFileWithinRoot(fsys boxfs.FS, root string, opened any) error {
	actual, _, ok := openFilePath(opened)
	if !ok {
		return nil
	}
	root, err := fsys.EvalSymlinks(root)
	if err != nil {
		return err
	}
	if !pathWithinRoot(root, actual) {
		return ErrPermissionDenied
	}
	return nil
}

// openFilePath is the real path of an open file, which the kernel tracks on Linux and
// which follows renames of the folders above it. Once the file is removed, deleted is
// true and path is where it was. ok is false elsewhere and for a file without a
// descriptor path, such as an in-memory one or one a NAS worker holds.
func openFilePath(opened any) (path string, deleted bool, ok bool) {
	if runtime.GOOS != "linux" {
		return "", false, false
	}
	descriptor, ok := opened.(interface {
		Fd() uintptr
		Stat() (fs.FileInfo, error)
	})
	if !ok {
		return "", false, false
	}
	actual, err := os.Readlink("/proc/self/fd/" + strconv.FormatUint(uint64(descriptor.Fd()), 10))
	if err != nil || !filepath.IsAbs(actual) {
		return "", false, false
	}
	trimmed, marked := strings.CutSuffix(actual, " (deleted)")
	if marked && !namesOpenFile(descriptor, actual) {
		return trimmed, true, true
	}
	return actual, false, true
}

// namesOpenFile reports whether path is the open file itself. The kernel marks a removed
// file by adding " (deleted)" to its path, which a live name can also end with.
func namesOpenFile(opened interface{ Stat() (fs.FileInfo, error) }, path string) bool {
	openInfo, err := opened.Stat()
	if err != nil {
		return false
	}
	named, err := os.Lstat(path)
	return err == nil && os.SameFile(openInfo, named)
}
