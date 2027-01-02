//go:build linux

package filesystem

import (
	"bufio"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

// MountType returns the type of the mount holding path as the kernel names
// it, such as "ext4", "nfs4" or "fuse.rclone", or "" when it is unknown.
// Unlike statfs it tells FUSE filesystems apart.
func MountType(path string) string {
	file, err := os.Open("/proc/self/mountinfo")
	if err != nil {
		return ""
	}
	defer file.Close()
	return mountType(file, filepath.Clean(path))
}

// mountType reads mountinfo lines and returns the type of the last, which is
// the topmost, of the longest mount points holding path.
func mountType(r io.Reader, path string) string {
	best, kind := -1, ""
	scanner := bufio.NewScanner(r)
	scanner.Buffer(make([]byte, 0, 4096), 1<<20)
	for scanner.Scan() {
		before, after, ok := strings.Cut(scanner.Text(), " - ")
		fields, tail := strings.Fields(before), strings.Fields(after)
		if !ok || len(fields) < 5 || len(tail) < 1 {
			continue
		}
		point := unescapeMount(fields[4])
		if !holds(point, path) || len(point) < best {
			continue
		}
		best, kind = len(point), tail[0]
	}
	return kind
}

func holds(point, path string) bool {
	return point == "/" || path == point || strings.HasPrefix(path, point+"/")
}

// unescapeMount undoes the octal escapes mountinfo uses for spaces, tabs,
// newlines and backslashes.
func unescapeMount(s string) string {
	if !strings.Contains(s, `\`) {
		return s
	}
	var out strings.Builder
	for i := 0; i < len(s); i++ {
		if s[i] == '\\' && i+4 <= len(s) {
			if n, err := strconv.ParseUint(s[i+1:i+4], 8, 8); err == nil {
				out.WriteByte(byte(n))
				i += 3
				continue
			}
		}
		out.WriteByte(s[i])
	}
	return out.String()
}
