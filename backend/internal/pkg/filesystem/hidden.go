package filesystem

import (
	"bytes"
	"errors"
	"io"
	"io/fs"
	"os"
	"path/filepath"
)

// HiddenListName is the file whose lines name the entries of its folder that file managers
// hide without a dot name. GLib reads it for Nautilus, Thunar and Nemo, and KIO for Dolphin.
const HiddenListName = ".hidden"

// MaxHiddenListBytes bounds a .hidden file that is read or rewritten.
const MaxHiddenListBytes = 1 << 20

// ErrHiddenListUnusable is a .hidden that is not a regular file of at most MaxHiddenListBytes.
var ErrHiddenListUnusable = errors.New("the folder's .hidden file is not a regular file of at most 1 MiB")

// HiddenList is a folder's .hidden file: its names in file order, and its permissions.
type HiddenList struct {
	Names []string
	// Exists is false when the folder has no .hidden file.
	Exists bool
	Perm   fs.FileMode
}

// ReadHiddenList reads dir's .hidden without following a link at its name, so a link
// cannot make the server read another file.
func ReadHiddenList(fsys FS, dir string) (HiddenList, error) {
	path := filepath.Join(dir, HiddenListName)
	info, err := fsys.Lstat(path)
	if errors.Is(err, fs.ErrNotExist) {
		return HiddenList{Perm: 0o644}, nil
	}
	if err != nil {
		return HiddenList{}, err
	}
	if !info.Mode().IsRegular() || info.Size() > MaxHiddenListBytes {
		return HiddenList{}, ErrHiddenListUnusable
	}
	file, err := fsys.OpenFile(path, os.O_RDONLY|openHiddenListFlags, 0)
	if err != nil {
		return HiddenList{}, err
	}
	defer file.Close()
	// Checked again on the open file, which a swap after Lstat cannot change.
	opened, err := file.Stat()
	if err != nil {
		return HiddenList{}, err
	}
	if !opened.Mode().IsRegular() || !SameFile(info, opened) {
		return HiddenList{}, ErrHiddenListUnusable
	}
	data, err := io.ReadAll(io.LimitReader(file, MaxHiddenListBytes+1))
	if err != nil {
		return HiddenList{}, err
	}
	if len(data) > MaxHiddenListBytes {
		return HiddenList{}, ErrHiddenListUnusable
	}
	return HiddenList{Names: ParseHiddenNames(data), Exists: true, Perm: opened.Mode().Perm()}, nil
}

// HiddenNames is the set of names dir's .hidden lists. A missing or unusable file lists
// nothing, so a listing never fails because of it.
func HiddenNames(fsys FS, dir string) map[string]struct{} {
	list, err := ReadHiddenList(fsys, dir)
	if err != nil || len(list.Names) == 0 {
		return nil
	}
	names := make(map[string]struct{}, len(list.Names))
	for _, name := range list.Names {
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
