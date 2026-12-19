//go:build !linux

package service

import (
	"io/fs"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// modesEditable: Windows chmod maps only the owner's write bit, and the desktop app edits
// permissions on Linux alone, so Properties offers none here.
const modesEditable = false

func (s *fileService) permissions(*model.MountPoint, string, string, fs.FileInfo) *model.ItemPermissions {
	return nil
}

func changeMode(filesystem.FS, *mounts, *Identity, string, fs.FileInfo, fs.FileMode) (fs.FileMode, error) {
	return 0, ErrModeUnsupported
}
