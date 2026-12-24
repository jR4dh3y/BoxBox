package filesystem

import (
	"bytes"
	"errors"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/spf13/afero"
)

// HiddenListName is the file whose lines name the entries of its folder that file managers
// hide without a dot name. GLib reads it for Nautilus, Thunar and Nemo, and KIO for Dolphin.
const HiddenListName = ".hidden"

// MaxHiddenListBytes bounds a .hidden file that is read or rewritten.
const MaxHiddenListBytes = 1 << 20

// ErrHiddenListUnusable is a .hidden that is not a regular file of at most MaxHiddenListBytes.
var ErrHiddenListUnusable = errors.New("the folder's .hidden file is not a regular file of at most 1 MiB")

// rootFiles keeps every operation relative to the same open directory.
type rootFiles struct{ *os.Root }

func (r rootFiles) OpenFile(name string, flags int, perm fs.FileMode) (afero.File, error) {
	return r.Root.OpenFile(name, flags, perm)
}

func (r rootFiles) ChmodFile(file afero.File, perm fs.FileMode) error {
	opened, ok := file.(*os.File)
	if !ok {
		return errors.ErrUnsupported
	}
	return opened.Chmod(perm)
}

func (a *AferoFS) hiddenFolder(dir string) (fileOps, string, func(), error) {
	if err := validateFilesystemPath(dir); err != nil {
		return nil, "", nil, err
	}
	if _, ok := a.fs.(*afero.OsFs); !ok {
		// MemMapFs has no symlinks.
		return a, filepath.Join(dir, HiddenListName), func() {}, nil
	}
	root, err := openResolvedFolder(dir)
	if err != nil {
		return nil, "", nil, err
	}
	return rootFiles{root}, HiddenListName, func() { root.Close() }, nil
}

func (a *AferoFS) ReadHiddenList(dir string) ([]byte, error) {
	folder, path, close, err := a.hiddenFolder(dir)
	if err != nil {
		return nil, err
	}
	defer close()
	data, _, err := readHiddenList(folder, path)
	return data, err
}

func (a *AferoFS) SetHidden(dir, name string, hidden bool) (bool, error) {
	folder, path, close, err := a.hiddenFolder(dir)
	if err != nil {
		return false, err
	}
	defer close()
	data, info, err := readHiddenList(folder, path)
	if err != nil {
		return false, err
	}
	names := ParseHiddenNames(data)
	listed := slices.Contains(names, name)
	if listed == hidden || (hidden && strings.HasPrefix(name, ".")) {
		return listed, nil
	}
	if hidden {
		names = append(names, name)
	} else {
		names = slices.DeleteFunc(names, func(entry string) bool { return entry == name })
	}
	if len(names) == 0 {
		err := folder.Remove(path)
		if errors.Is(err, fs.ErrNotExist) {
			err = nil
		}
		return false, err
	}
	data = FormatHiddenNames(names)
	if len(data) > MaxHiddenListBytes {
		return false, ErrHiddenListUnusable
	}
	return hidden, ReplaceFile(folder, path, data, info)
}

func readHiddenList(fsys fileOps, path string) ([]byte, fs.FileInfo, error) {
	info, err := fsys.Lstat(path)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil, nil
	}
	if err != nil {
		return nil, nil, err
	}
	if !info.Mode().IsRegular() || info.Size() > MaxHiddenListBytes {
		return nil, nil, ErrHiddenListUnusable
	}
	file, err := fsys.OpenFile(path, os.O_RDONLY|openHiddenListFlags, 0)
	if err != nil {
		return nil, nil, err
	}
	defer file.Close()
	// Checked again on the open file, which a swap after Lstat cannot change.
	opened, err := file.Stat()
	if err != nil {
		return nil, nil, err
	}
	if !opened.Mode().IsRegular() || !SameFile(info, opened) {
		return nil, nil, ErrHiddenListUnusable
	}
	data, err := io.ReadAll(io.LimitReader(file, MaxHiddenListBytes+1))
	if err != nil {
		return nil, nil, err
	}
	if len(data) > MaxHiddenListBytes {
		return nil, nil, ErrHiddenListUnusable
	}
	return data, opened, nil
}

// HiddenNames is the set of names dir's .hidden lists. A missing or unusable file lists
// nothing, so a listing never fails because of it.
func HiddenNames(fsys FS, dir string) map[string]struct{} {
	data, err := fsys.ReadHiddenList(dir)
	if err != nil || len(data) == 0 {
		return nil
	}
	list := ParseHiddenNames(data)
	names := make(map[string]struct{}, len(list))
	for _, name := range list {
		names[name] = struct{}{}
	}
	return names
}

// ParseHiddenNames reads one name per line, as GLib does. Blank lines name nothing, and a
// carriage return before the line feed is dropped, so a file saved on Windows still works.
func ParseHiddenNames(data []byte) []string {
	var names []string
	for line := range bytes.SplitSeq(data, []byte{'\n'}) {
		line = bytes.TrimSuffix(line, []byte{'\r'})
		if len(line) > 0 {
			names = append(names, string(line))
		}
	}
	return names
}

// FormatHiddenNames is the file ParseHiddenNames reads back as names.
func FormatHiddenNames(names []string) []byte {
	var data bytes.Buffer
	for _, name := range names {
		data.WriteString(name)
		data.WriteByte('\n')
	}
	return data.Bytes()
}
