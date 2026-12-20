package filesystem

import (
	"io/fs"
	"os"

	"github.com/spf13/afero/mem"
)

// FileID names a file on its host: the device and inode behind every path,
// link or mount that reaches it. A FileInfo from a filesystem that reads files
// elsewhere, such as the file worker, carries it in a WorkerSys.
type FileID struct {
	Device uint64
	Inode  uint64
}

// IDOf returns the file info's FileID, if its filesystem reports one.
func IDOf(info fs.FileInfo) (FileID, bool) {
	if sys, ok := info.Sys().(WorkerSys); ok {
		return sys.ID, sys.ID.Inode != 0
	}
	return osFileID(info)
}

// SameFile reports whether a and b describe one file reached by two paths,
// such as through overlapping or bind mounts. Unknown IDs are not the same.
func SameFile(a, b fs.FileInfo) bool {
	if left, ok := a.(*mem.FileInfo); ok {
		right, ok := b.(*mem.FileInfo)
		return ok && left.FileData == right.FileData
	}
	if os.SameFile(a, b) {
		return true
	}
	left, ok := IDOf(a)
	if !ok {
		return false
	}
	right, ok := IDOf(b)
	return ok && left == right
}
