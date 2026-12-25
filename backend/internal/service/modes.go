package service

import (
	"context"
	"errors"
	"io/fs"
)

// SetMode gives one item the permission bits perm, 0 to 0o777, and returns the bits it has
// afterwards. A link is refused rather than followed.
func (s *fileService) SetMode(ctx context.Context, path string, perm fs.FileMode) (fs.FileMode, error) {
	if !modesEditable {
		return 0, ErrModeUnsupported
	}
	if perm&^fs.ModePerm != 0 {
		return 0, ErrInvalidOperation
	}
	_, fsPath, err := s.resolveAuth(ctx, path, writeEntry, ActionEdit)
	if err != nil {
		return 0, err
	}
	info, err := s.fs.Lstat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return 0, ErrPathNotFound
		}
		return 0, err
	}
	mode, err := changeMode(s.fs, s.mounts, s.identity, fsPath, info, perm)
	if err != nil {
		return 0, err
	}
	return mode.Perm(), nil
}

// modeBelow is what applying a folder's permission bits gives an entry inside it, as the
// desktop app does: a folder takes them as they are, a file keeps execute only if its owner
// could already run it. Links and special files are left alone.
func modeBelow(perm fs.FileMode, info fs.FileInfo) (fs.FileMode, bool) {
	switch {
	case info.IsDir():
		return perm, true
	case info.Mode().IsRegular() && info.Mode()&0o100 != 0:
		return perm, true
	case info.Mode().IsRegular():
		return perm &^ 0o111, true
	}
	return 0, false
}
