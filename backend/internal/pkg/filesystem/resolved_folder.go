package filesystem

import (
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// A resolved path contains no symlinks. Walk from the volume root, checking
// each child against its entry in the already pinned parent.
func walkResolvedFolder(dir string) (*os.Root, error) {
	if !filepath.IsAbs(dir) {
		return nil, ErrInvalidPath
	}
	volume := filepath.VolumeName(dir) + string(filepath.Separator)
	parent, err := os.OpenRoot(volume)
	if err != nil {
		return nil, err
	}
	for part := range strings.SplitSeq(strings.TrimPrefix(filepath.Clean(dir), volume), string(filepath.Separator)) {
		if part == "" {
			continue
		}
		child, err := parent.OpenRoot(part + "/.")
		if err == nil {
			err = folderStillAt(parent, child, part)
		}
		parent.Close()
		if err != nil {
			if child != nil {
				child.Close()
			}
			return nil, fs.ErrPermission
		}
		parent = child
	}
	return parent, nil
}
