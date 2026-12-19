//go:build !linux

package filesystem

import "os"

func chmodOSFile(file *os.File, mode os.FileMode) error {
	return file.Chmod(mode)
}
