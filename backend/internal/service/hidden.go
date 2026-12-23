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

// hiddenLists serializes edits of .hidden files, which are read, changed and written back,
// across every account's file service: NAS accounts can share a folder.
var hiddenLists sync.Mutex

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

	hiddenLists.Lock()
	defer hiddenLists.Unlock()
	list, err := filesystem.ReadHiddenList(s.fs, folder)
	if err != nil {
		return nil, err
	}
	names, changed := withHidden(list.Names, name, hidden)
	if changed {
		listPath := filepath.Join(folder, filesystem.HiddenListName)
		if len(names) == 0 {
			err = s.fs.Remove(listPath)
		} else {
			err = replaceFile(s.fs, listPath, filesystem.FormatHiddenNames(names), list.Perm)
		}
		if err != nil && !errors.Is(err, fs.ErrNotExist) {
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
