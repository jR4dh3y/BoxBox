//go:build !unix

package filesystem

import "io/fs"

// osFileID has no portable source here, so files are compared by path only.
func osFileID(fs.FileInfo) (FileID, bool) {
	return FileID{}, false
}
