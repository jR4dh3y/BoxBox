package service

import "slices"

// Identity is whom the kernel checks file access against: this process, or in NAS mode the
// account's worker, which the supervisor starts with exactly these ids.
type Identity struct {
	UID uint32
	GID uint32
	// Groups are the supplementary groups.
	Groups []uint32
}

// inGroup reports whether the kernel counts gid as one of this identity's groups.
func (i Identity) inGroup(gid uint32) bool {
	return i.GID == gid || slices.Contains(i.Groups, gid)
}

// actingIdentity is the configured identity, or this process's; nil where neither is known.
func actingIdentity(configured *Identity) *Identity {
	if configured != nil {
		return configured
	}
	if identity, ok := processIdentity(); ok {
		return &identity
	}
	return nil
}
