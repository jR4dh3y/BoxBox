//go:build !linux

package filesystem

import (
	"errors"
	"os"
)

// Without inotify the catalog checks folders on a timer instead.
func addWatchOS(*os.File, string, uint32) (int, error) { return 0, errors.ErrUnsupported }

func filesystemTypeOS(string) (int64, error) { return 0, errors.ErrUnsupported }
