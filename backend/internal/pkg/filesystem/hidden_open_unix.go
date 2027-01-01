//go:build unix

package filesystem

import "syscall"

// openHiddenListFlags make an open fail on a link at the final name instead of following it,
// and return at once on a FIFO, which an open for reading would otherwise wait on.
const openHiddenListFlags = syscall.O_NOFOLLOW | syscall.O_NONBLOCK
