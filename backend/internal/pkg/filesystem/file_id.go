package filesystem

import "io/fs"

// FileID names a file on its host: the device and inode behind every path,
// link or mount that reaches it. A FileInfo from a filesystem that reads files
// elsewhere, such as the file worker, carries it as Sys().
type FileID struct {
	Device uint64
	Inode  uint64
}

// IDOf returns the file info's FileID, if its filesystem reports one.
func IDOf(info fs.FileInfo) (FileID, bool) {
	if id, ok := info.Sys().(FileID); ok {
		return id, true
	}
	return osFileID(info)
}

// SameFile reports whether a and b describe one file reached by two paths,
// such as through overlapping or bind mounts. Unknown IDs are not the same.
func SameFile(a, b fs.FileInfo) bool {
	left, ok := IDOf(a)
	if !ok {
		return false
	}
	right, ok := IDOf(b)
	return ok && left == right
}
