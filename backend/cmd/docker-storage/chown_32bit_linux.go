//go:build linux && (386 || amd64p32 || arm || armbe || mips || mipsle || mips64p32 || mips64p32le || ppc || s390 || sparc)
// +build linux
// +build 386 amd64p32 arm armbe mips mipsle mips64p32 mips64p32le ppc s390 sparc

package main

import (
	"fmt"
	"math"
)

// chownIDs narrows Linux's 32-bit ID space to int. On these architectures int
// cannot hold IDs above math.MaxInt32, so reject them instead of chowning to a
// wrapped ID.
func chownIDs(uid, gid uint32) (int, int, error) {
	if uid > math.MaxInt32 || gid > math.MaxInt32 {
		return 0, 0, fmt.Errorf("PUID or PGID exceeds the largest ID on a 32-bit platform of %d", math.MaxInt32)
	}
	return int(uid), int(gid), nil
}
