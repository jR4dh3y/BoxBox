//go:build unix

package service

import "syscall"

func isDirectoryWritable(path string) bool {
	return syscall.Access(path, 0x2|0x1) == nil
}
