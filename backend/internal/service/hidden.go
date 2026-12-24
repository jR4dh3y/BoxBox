package service

import (
	"context"
	"errors"
	"io/fs"
	"path/filepath"
	"slices"
	"strings"
	"sync"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// ErrUnlistableName is a name a .hidden line cannot hold: it has a line break in it, or
// ends in a carriage return, which reading drops.
var ErrUnlistableName = errors.New("a name with a line break cannot be hidden")

// hiddenLists serializes edits of each folder's .hidden, which is read, changed and written
// back, across every account's file service, as NAS accounts can share a folder. Edits of
// other folders do not wait, so one stalled worker holds up only its own folder.
var hiddenLists = folderLocks{held: make(map[string]*folderLock)}

type folderLocks struct {
	mu   sync.Mutex
	held map[string]*folderLock
}

type folderLock struct {
	sync.Mutex
	// users counts the holder and the waiters, so the entry goes with the last of them.
	users int
}

// lock waits for folder's lock and returns its release.
func (l *folderLocks) lock(folder string) func() {
	l.mu.Lock()
	entry := l.held[folder]
	if entry == nil {
		entry = &folderLock{}
		l.held[folder] = entry
	}
	entry.users++
	l.mu.Unlock()
	entry.Lock()
	return func() {
		entry.Unlock()
		l.mu.Lock()
		if entry.users--; entry.users == 0 {
			delete(l.held, folder)
		}
		l.mu.Unlock()
	}
}

// SetHidden lists the item in its folder's .hidden file, or takes it out, so file managers
// hide it without a rename. A dot name is hidden already and is not listed. An emptied
// .hidden is removed, as Nautilus Hide does.
func (s *fileService) SetHidden(ctx context.Context, path string, hidden bool) (*model.FileInfo, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	// The entry itself, so hiding a link hides the link.
	mount, fsPath, err := s.mounts.resolve(path, writeEntry)
	if err != nil {
		return nil, err
	}
	root, err := s.fs.EvalSymlinks(mount.Path)
	if err != nil {
		return nil, err
	}
	// A mount's root has no folder on the mount to be listed in; a mount of / is its own parent.
	folder := filepath.Dir(fsPath)
	if filepath.Clean(fsPath) == root || !pathWithinRoot(root, folder) {
		return nil, ErrInvalidOperation
	}
	name := filepath.Base(fsPath)
	if strings.ContainsRune(name, '\n') || strings.HasSuffix(name, "\r") {
		return nil, ErrUnlistableName
	}
	if err := s.mounts.requireWritablePath(folder, false); err != nil {
		return nil, err
	}

	defer hiddenLists.lock(folder)()
	list, err := filesystem.ReadHiddenList(s.fs, folder)
	if err != nil {
		return nil, err
	}
	names, changed := withHidden(list.Names, name, hidden)
	if changed {
		listPath := filepath.Join(folder, filesystem.HiddenListName)
		if len(names) == 0 {
			err = s.fs.Remove(listPath)
			if errors.Is(err, fs.ErrNotExist) {
				err = nil
			}
		} else {
			data := filesystem.FormatHiddenNames(names)
			if len(data) > filesystem.MaxHiddenListBytes {
				return nil, filesystem.ErrHiddenListUnusable
			}
			err = replaceFile(s.fs, listPath, data, list.Perm, list.Exists)
		}
		if err != nil {
			return nil, err
		}
	}

	info, err := s.fs.Lstat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	item := fileutil.ToFileInfo(info.Name(), path, info)
	item.Hidden = slices.Contains(names, name)
	return &item, nil
}

// withHidden is names with name listed or not, in file order, and whether that changed them.
func withHidden(names []string, name string, hidden bool) ([]string, bool) {
	if hidden {
		if strings.HasPrefix(name, ".") || slices.Contains(names, name) {
			return names, false
		}
		return append(slices.Clone(names), name), true
	}
	kept := slices.DeleteFunc(slices.Clone(names), func(listed string) bool { return listed == name })
	return kept, len(kept) != len(names)
}
