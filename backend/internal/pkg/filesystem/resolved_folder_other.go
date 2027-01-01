//go:build !linux

package filesystem

import "os"

func openResolvedFolder(dir string) (*os.Root, error) {
	return walkResolvedFolder(dir)
}
