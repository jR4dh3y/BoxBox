// Package filesystem provides a filesystem abstraction layer wrapping afero.
// This allows for easy testing with in-memory filesystems and consistent
// filesystem operations across the application.
package filesystem

import (
	"crypto/rand"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"syscall"

	"github.com/spf13/afero"
	"github.com/spf13/afero/mem"
)

// FS provides an abstraction over filesystem operations.
// It wraps afero.Fs to provide a consistent interface for file operations.
type FS interface {
	// ReadDir reads the directory named by dirname and returns a list of directory entries.
	ReadDir(name string) ([]fs.DirEntry, error)

	// ReadDirLimit reads at most limit entries and reports whether more exist.
	ReadDirLimit(name string, limit int) ([]fs.DirEntry, bool, error)

	// ReadDirPreview selects up to three entries for a folder tile.
	ReadDirPreview(name string, includeHidden bool) ([]fs.FileInfo, error)

	// ReadHiddenList and SetHidden use a single pinned, already resolved folder.
	ReadHiddenList(dir string) ([]byte, error)
	SetHidden(dir, name string, hidden bool) (listed bool, err error)

	// ReadDirFileInfoLimit reads metadata for a bounded directory listing.
	ReadDirFileInfoLimit(name string, limit int) ([]fs.FileInfo, bool, error)

	// EvalSymlinks returns the path after evaluating symbolic links.
	EvalSymlinks(path string) (string, error)

	// Readlink returns the stored target of a symbolic link.
	Readlink(path string) (string, error)

	// Symlink creates newname as a symbolic link to oldname.
	Symlink(oldname, newname string) error

	// Stat returns a FileInfo describing the named file.
	Stat(name string) (fs.FileInfo, error)

	// Lstat returns information about the path without following a final symlink.
	Lstat(name string) (fs.FileInfo, error)

	// Open opens the named file for reading.
	Open(name string) (afero.File, error)

	// Create creates or truncates the named file.
	Create(name string) (afero.File, error)

	// Remove removes the named file or empty directory.
	Remove(name string) error

	// RemoveEmptyDirectory removes only a directory with no entries.
	RemoveEmptyDirectory(name string) error

	// RemoveAll removes path and any children it contains.
	RemoveAll(path string) error

	// Rename renames (moves) oldpath to newpath.
	Rename(oldpath, newpath string) error

	// RenameNoReplace publishes oldpath at newpath only if newpath does not exist.
	RenameNoReplace(oldpath, newpath string) error

	// MkdirAllWithin creates directories relative to an already resolved root,
	// keeping the mutation confined even if a parent is replaced by a symlink.
	MkdirAllWithin(root, path string, perm os.FileMode) error

	// RemoveFileWithin removes the entry at path below an already resolved root
	// after verify accepts its Lstat info. The check and the removal resolve path
	// through the same opened root, so neither can leave it. On disk the entry is
	// moved aside before the final check, so an entry that replaces path during
	// the call is never removed. verify may run more than once.
	RemoveFileWithin(root, path string, verify func(fs.FileInfo) error) error

	// MkdirAll creates a directory named path, along with any necessary parents.
	MkdirAll(path string, perm os.FileMode) error

	// Mkdir creates one new directory and fails when it already exists.
	Mkdir(path string, perm os.FileMode) error

	// Chmod changes the mode bits of the named file or directory.
	Chmod(name string, mode os.FileMode) error

	// ChmodFile changes the mode bits of an open file. It acts on the open
	// file, so a path replaced by a symlink after the open is not followed. On
	// Linux the file may be an O_PATH descriptor.
	ChmodFile(file afero.File, mode os.FileMode) error

	// Exists checks if a file or directory exists at the given path.
	Exists(path string) (bool, error)

	// IsDir checks if the path is a directory.
	IsDir(path string) (bool, error)

	// OpenFile opens a file using the given flags and permissions.
	OpenFile(name string, flag int, perm os.FileMode) (afero.File, error)

	// WriteFile writes data to a file, creating it if necessary.
	WriteFile(name string, data []byte, perm os.FileMode) error

	// ReadFile reads the entire contents of a file.
	ReadFile(name string) ([]byte, error)

	// FreeSpace returns the bytes an unprivileged writer can still use on the
	// filesystem holding path. Any error means the space is unknown.
	FreeSpace(path string) (uint64, error)
}

// WorkerSys is what FileInfo.Sys holds where a raw stat cannot cross a process
// boundary, as from a NAS worker. An ID with Inode 0 is unknown; only single
// item stats carry an Owner.
type WorkerSys struct {
	ID    FileID
	Owner *Owner
}

// Owner is a file's owning user and group IDs.
type Owner struct {
	UID uint32 `json:"uid"`
	GID uint32 `json:"gid"`
}

// AferoFS implements FS using afero.Fs
type AferoFS struct {
	fs afero.Fs
}

// ErrWorkerUnavailable means a NAS file worker could not be started, or
// stopped while a call was in flight. That call may or may not have taken
// effect, so callers must not replay it.
var ErrWorkerUnavailable = errors.New("file worker unavailable")

// ErrInvalidPath reports a path with a NUL byte or a ".." component.
var ErrInvalidPath = errors.New("invalid filesystem path")

func validateFilesystemPath(path string) error {
	if strings.ContainsRune(path, '\x00') {
		return ErrInvalidPath
	}

	normalizedPath := strings.ReplaceAll(path, `\`, "/")
	for _, component := range strings.Split(normalizedPath, "/") {
		if component == ".." {
			return ErrInvalidPath
		}
	}
	return nil
}

// NewOsFS creates a new AferoFS using the real OS filesystem
func NewOsFS() *AferoFS {
	return &AferoFS{fs: afero.NewOsFs()}
}

// NewMemMapFS creates a new AferoFS using an in-memory filesystem (for testing)
func NewMemMapFS() *AferoFS {
	return &AferoFS{fs: afero.NewMemMapFs()}
}

// ReadDir reads the directory named by dirname and returns a list of directory entries.
func (a *AferoFS) ReadDir(name string) ([]fs.DirEntry, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	if _, ok := a.fs.(*afero.OsFs); ok {
		return os.ReadDir(name)
	}
	entries, err := afero.ReadDir(a.fs, name)
	if err != nil {
		return nil, err
	}

	dirEntries := make([]fs.DirEntry, len(entries))
	for i, entry := range entries {
		dirEntries[i] = &dirEntry{info: entry}
	}
	return dirEntries, nil
}

func (a *AferoFS) ReadDirLimit(name string, limit int) ([]fs.DirEntry, bool, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, false, err
	}
	name = filepath.Clean("/" + name)
	if limit < 1 {
		entries, err := a.ReadDir(name)
		return entries, false, err
	}
	if _, ok := a.fs.(*afero.OsFs); ok {
		directory, err := os.Open(name)
		if err != nil {
			return nil, false, err
		}
		defer directory.Close()
		entries, err := directory.ReadDir(limit + 1)
		if err != nil && !errors.Is(err, io.EOF) {
			return nil, false, err
		}
		truncated := len(entries) > limit
		if truncated {
			entries = entries[:limit]
		}
		return entries, truncated, nil
	}

	directory, err := a.fs.Open(name)
	if err != nil {
		return nil, false, err
	}
	defer directory.Close()
	infos, err := directory.Readdir(limit + 1)
	if err != nil && !errors.Is(err, io.EOF) {
		return nil, false, err
	}
	truncated := len(infos) > limit
	if truncated {
		infos = infos[:limit]
	}
	entries := make([]fs.DirEntry, len(infos))
	for index, info := range infos {
		entries[index] = &dirEntry{info: info}
	}
	return entries, truncated, nil
}

func (a *AferoFS) ReadDirFileInfoLimit(name string, limit int) ([]fs.FileInfo, bool, error) {
	if _, ok := a.fs.(*afero.OsFs); ok {
		entries, truncated, err := a.ReadDirLimit(name, limit)
		if err != nil {
			return nil, false, err
		}
		if truncated {
			return nil, true, nil
		}

		infos := make([]fs.FileInfo, 0, len(entries))
		for _, entry := range entries {
			info, err := entry.Info()
			if err != nil {
				continue
			}
			infos = append(infos, info)
		}
		return infos, false, nil
	}

	if err := validateFilesystemPath(name); err != nil {
		return nil, false, err
	}
	name = filepath.Clean("/" + name)

	directory, err := a.fs.Open(name)
	if err != nil {
		return nil, false, err
	}
	defer directory.Close()

	count := -1
	if limit > 0 {
		count = limit + 1
	}
	infos, err := directory.Readdir(count)
	if err != nil && !errors.Is(err, io.EOF) {
		return nil, false, err
	}
	truncated := limit > 0 && len(infos) > limit
	if truncated {
		return nil, true, nil
	}
	return infos, false, nil
}

func (a *AferoFS) EvalSymlinks(path string) (string, error) {
	if err := validateFilesystemPath(path); err != nil {
		return "", err
	}
	path = filepath.Clean("/" + path)
	if _, ok := a.fs.(*afero.OsFs); ok {
		return filepath.EvalSymlinks(path)
	}
	// MemMapFs does not implement symbolic links.
	return filepath.Clean(path), nil
}

func (a *AferoFS) Readlink(path string) (string, error) {
	if err := validateFilesystemPath(path); err != nil {
		return "", err
	}
	path = filepath.Clean("/" + path)
	if reader, ok := a.fs.(afero.LinkReader); ok {
		return reader.ReadlinkIfPossible(path)
	}
	return "", afero.ErrNoReadlink
}

func (a *AferoFS) Symlink(oldname, newname string) error {
	if err := validateFilesystemPath(newname); err != nil {
		return err
	}
	newname = filepath.Clean("/" + newname)
	if linker, ok := a.fs.(afero.Linker); ok {
		return linker.SymlinkIfPossible(oldname, newname)
	}
	return afero.ErrNoSymlink
}

func (a *AferoFS) ChmodFile(file afero.File, mode os.FileMode) error {
	if osFile, ok := file.(*os.File); ok {
		return chmodOSFile(osFile, mode)
	}
	if memFile, ok := file.(*mem.File); ok {
		info := memFile.Info()
		mem.SetMode(info.FileData, info.Mode()&^os.ModePerm|mode.Perm())
		return nil
	}
	return errors.ErrUnsupported
}

// Stat returns a FileInfo describing the named file.
func (a *AferoFS) Stat(name string) (fs.FileInfo, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	return a.fs.Stat(name)
}

func (a *AferoFS) Lstat(name string) (fs.FileInfo, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	if _, ok := a.fs.(*afero.OsFs); ok {
		return os.Lstat(name)
	}
	if lstat, ok := a.fs.(afero.Lstater); ok {
		info, _, err := lstat.LstatIfPossible(name)
		return info, err
	}
	return a.fs.Stat(name)
}

// Open opens the named file for reading.
func (a *AferoFS) Open(name string) (afero.File, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	return a.fs.Open(name)
}

// Create creates or truncates the named file.
func (a *AferoFS) Create(name string) (afero.File, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	return a.fs.Create(name)
}

// Remove removes the named file or empty directory.
func (a *AferoFS) Remove(name string) error {
	if err := validateFilesystemPath(name); err != nil {
		return err
	}
	name = filepath.Clean("/" + name)
	return a.fs.Remove(name)
}

// RemoveEmptyDirectory leaves files and nonempty directories intact.
func (a *AferoFS) RemoveEmptyDirectory(name string) error {
	if err := validateFilesystemPath(name); err != nil {
		return err
	}
	name = filepath.Clean("/" + name)
	if _, ok := a.fs.(*afero.OsFs); ok {
		if err := syscall.Rmdir(name); err != nil {
			return &fs.PathError{Op: "rmdir", Path: name, Err: err}
		}
		return nil
	}

	dir, err := a.fs.Open(name)
	if err != nil {
		return err
	}
	defer dir.Close()
	info, err := dir.Stat()
	if err != nil {
		return err
	}
	if !info.IsDir() {
		return syscall.ENOTDIR
	}
	entries, err := dir.Readdirnames(1)
	if err != nil && !errors.Is(err, io.EOF) {
		return err
	}
	if len(entries) != 0 {
		return syscall.ENOTEMPTY
	}
	return a.fs.Remove(name)
}

// RemoveAll removes path and any children it contains.
func (a *AferoFS) RemoveAll(path string) error {
	if err := validateFilesystemPath(path); err != nil {
		return err
	}
	path = filepath.Clean("/" + path)
	return a.fs.RemoveAll(path)
}

// Rename renames (moves) oldpath to newpath.
func (a *AferoFS) Rename(oldpath, newpath string) error {
	if err := validateFilesystemPath(oldpath); err != nil {
		return err
	}
	if err := validateFilesystemPath(newpath); err != nil {
		return err
	}
	oldpath = filepath.Clean("/" + oldpath)
	newpath = filepath.Clean("/" + newpath)
	return a.fs.Rename(oldpath, newpath)
}

func (a *AferoFS) RenameNoReplace(oldpath, newpath string) error {
	if err := validateFilesystemPath(oldpath); err != nil {
		return err
	}
	if err := validateFilesystemPath(newpath); err != nil {
		return err
	}
	oldpath = filepath.Clean("/" + oldpath)
	newpath = filepath.Clean("/" + newpath)
	if _, ok := a.fs.(*afero.OsFs); ok {
		return renameNoReplaceOS(oldpath, newpath)
	}
	if _, err := a.fs.Stat(newpath); err == nil {
		return fs.ErrExist
	} else if !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	return a.fs.Rename(oldpath, newpath)
}

func renameNoReplaceWithLink(oldpath, newpath string, link func(string, string) error) error {
	if err := link(oldpath, newpath); err != nil {
		return err
	}
	if err := os.Remove(oldpath); err != nil {
		_ = os.Remove(newpath)
		return err
	}
	return nil
}

// FreeSpace is unknown for in-memory filesystems.
func (a *AferoFS) FreeSpace(path string) (uint64, error) {
	if err := validateFilesystemPath(path); err != nil {
		return 0, err
	}
	if _, ok := a.fs.(*afero.OsFs); !ok {
		return 0, errors.ErrUnsupported
	}
	return freeSpaceOS(filepath.Clean("/" + path))
}

// MkdirAllWithin keeps directory creation beneath root at the filesystem boundary.
func (a *AferoFS) MkdirAllWithin(root, path string, perm os.FileMode) error {
	if err := validateFilesystemPath(root); err != nil {
		return err
	}
	if err := validateFilesystemPath(path); err != nil {
		return err
	}
	if !fs.ValidPath(filepath.ToSlash(path)) {
		return ErrInvalidPath
	}
	root = filepath.Clean("/" + root)
	if _, ok := a.fs.(*afero.OsFs); ok {
		directory, err := os.OpenRoot(root)
		if err != nil {
			return err
		}
		defer directory.Close()
		return directory.MkdirAll(path, perm)
	}
	// MemMapFs has no symlinks or external filesystem writers.
	return a.fs.MkdirAll(filepath.Join(root, filepath.Clean("/"+path)), perm)
}

func (a *AferoFS) RemoveFileWithin(root, path string, verify func(fs.FileInfo) error) error {
	if err := validateFilesystemPath(root); err != nil {
		return err
	}
	if err := validateFilesystemPath(path); err != nil {
		return err
	}
	if !fs.ValidPath(filepath.ToSlash(path)) {
		return ErrInvalidPath
	}
	root = filepath.Clean("/" + root)
	if _, ok := a.fs.(*afero.OsFs); ok {
		directory, err := os.OpenRoot(root)
		if err != nil {
			return err
		}
		defer directory.Close()
		return removeVerifiedEntry(directory, path, verify)
	}
	// MemMapFs has no symlinks or external filesystem writers.
	target := filepath.Join(root, filepath.Clean("/"+path))
	info, err := a.Lstat(target)
	if err != nil {
		return err
	}
	if err := verify(info); err != nil {
		return err
	}
	return a.fs.Remove(target)
}

// removeVerifiedEntry renames path to a private sibling and checks that entry,
// so a save that replaces path after the check cannot be the entry removed.
// A rejected entry, or one that cannot be removed, goes back to path unless
// something new has taken its name.
//
// Every step uses one handle on the folder, so renaming the folder cannot
// strand the entry. Once the entry is out of its name, the folder must still
// be at its path, reached without symlinks; a folder moved since the caller's
// checks, perhaps into a shared folder, keeps its file.
func removeVerifiedEntry(directory *os.Root, path string, verify func(fs.FileInfo) error) error {
	folder, err := directory.OpenRoot(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer folder.Close()
	name := filepath.Base(path)
	info, err := folder.Lstat(name)
	if err != nil {
		return err
	}
	// Checking first leaves a changed file in place instead of moving it twice.
	if err := verify(info); err != nil {
		return err
	}
	aside := ".boxbox-removing-" + rand.Text()
	if err := folder.Rename(name, aside); err != nil {
		return err
	}
	info, err = folder.Lstat(aside)
	if err == nil {
		err = verify(info)
	}
	// Checked last, right before removal, to leave the smallest window for a
	// folder move.
	if err == nil {
		err = folderStillAt(directory, folder, filepath.Dir(path))
	}
	if err == nil {
		if err = folder.Remove(aside); err == nil {
			return nil
		}
	}
	if restoreErr := restoreEntry(folder, aside, name); restoreErr != nil {
		return fmt.Errorf("%w; entry left at %s: %w", err, filepath.Join(filepath.Dir(path), aside), restoreErr)
	}
	return err
}

// errFolderMoved reports that a folder no longer sits at the path it was
// opened from.
var errFolderMoved = errors.New("folder moved during removal")

// folderStillAt reports whether folder is the directory at path below
// directory, with every step of path a real directory rather than a symlink.
func folderStillAt(directory *os.Root, folder *os.Root, path string) error {
	if path == "." {
		return nil
	}
	parts := strings.Split(filepath.ToSlash(path), "/")
	var step os.FileInfo
	for i := range parts {
		info, err := directory.Lstat(filepath.Join(parts[:i+1]...))
		if err != nil {
			return errors.Join(errFolderMoved, err)
		}
		if !info.IsDir() {
			return errFolderMoved
		}
		step = info
	}
	opened, err := folder.Stat(".")
	if err != nil {
		return err
	}
	if !os.SameFile(step, opened) {
		return errFolderMoved
	}
	return nil
}

// restoreByLink moves from back to to without replacing an entry at to. Where
// hard links are unsupported the entry stays at from, because a checked rename
// could still overwrite a file created between the check and the rename.
func restoreByLink(directory *os.Root, from, to string) error {
	if err := directory.Link(from, to); err != nil {
		return err
	}
	return directory.Remove(from)
}

// MkdirAll creates a directory named path, along with any necessary parents.
func (a *AferoFS) MkdirAll(path string, perm os.FileMode) error {
	if err := validateFilesystemPath(path); err != nil {
		return err
	}
	path = filepath.Clean("/" + path)
	return a.fs.MkdirAll(path, perm)
}

func (a *AferoFS) Mkdir(path string, perm os.FileMode) error {
	if err := validateFilesystemPath(path); err != nil {
		return err
	}
	return a.fs.Mkdir(filepath.Clean("/"+path), perm)
}

// Chmod changes the mode bits of the named file or directory.
func (a *AferoFS) Chmod(name string, mode os.FileMode) error {
	if err := validateFilesystemPath(name); err != nil {
		return err
	}
	name = filepath.Clean("/" + name)
	return a.fs.Chmod(name, mode)
}

// Exists checks if a file or directory exists at the given path.
func (a *AferoFS) Exists(path string) (bool, error) {
	if err := validateFilesystemPath(path); err != nil {
		return false, err
	}
	path = filepath.Clean("/" + path)
	return afero.Exists(a.fs, path)
}

// IsDir checks if the path is a directory.
func (a *AferoFS) IsDir(path string) (bool, error) {
	if err := validateFilesystemPath(path); err != nil {
		return false, err
	}
	path = filepath.Clean("/" + path)
	return afero.IsDir(a.fs, path)
}

// OpenFile opens a file using the given flags and permissions.
func (a *AferoFS) OpenFile(name string, flag int, perm os.FileMode) (afero.File, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	return a.fs.OpenFile(name, flag, perm)
}

// WriteFile writes data to a file, creating it if necessary.
func (a *AferoFS) WriteFile(name string, data []byte, perm os.FileMode) error {
	if err := validateFilesystemPath(name); err != nil {
		return err
	}
	name = filepath.Clean("/" + name)
	return afero.WriteFile(a.fs, name, data, perm)
}

// ReadFile reads the entire contents of a file.
func (a *AferoFS) ReadFile(name string) ([]byte, error) {
	if err := validateFilesystemPath(name); err != nil {
		return nil, err
	}
	name = filepath.Clean("/" + name)
	return afero.ReadFile(a.fs, name)
}

// dirEntry wraps fs.FileInfo to implement fs.DirEntry
type dirEntry struct {
	info fs.FileInfo
}

func (d *dirEntry) Name() string {
	return d.info.Name()
}

func (d *dirEntry) IsDir() bool {
	return d.info.IsDir()
}

func (d *dirEntry) Type() fs.FileMode {
	return d.info.Mode().Type()
}

func (d *dirEntry) Info() (fs.FileInfo, error) {
	return d.info, nil
}
