// Package watch reads folder changes from the kernel for the catalog.
//
// One inotify instance per indexed folder receives the events. The watches
// themselves are added through filesystem.Watching, so in NAS mode the
// account's worker adds them and the kernel checks that account's rights,
// while this process reads the events.
package watch

import "errors"

// Event is one change inside a watched folder.
type Event struct {
	Watch  int
	Mask   uint32
	Cookie uint32
	// Name is the entry inside the watched folder, or "" for the folder itself.
	Name string
}

// ErrUnsupported means the platform has no inotify; the catalog polls instead.
var ErrUnsupported = errors.New("folder watching is unsupported here")

// ErrLimit means the kernel refused more watches for this user.
var ErrLimit = errors.New("the system's limit on watched folders is reached")
