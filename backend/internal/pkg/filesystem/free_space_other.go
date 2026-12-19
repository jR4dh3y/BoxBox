//go:build !linux

package filesystem

import "errors"

// freeSpaceOS leaves the space unknown, so a transfer starts without warning.
func freeSpaceOS(string) (uint64, error) {
	return 0, errors.ErrUnsupported
}
