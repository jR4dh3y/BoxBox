//go:build linux

package service

import (
	"io/fs"
	"os"
	"os/user"
	"strconv"
	"sync"
	"syscall"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

var (
	userNames  sync.Map
	groupNames sync.Map
)

// lookupName returns the account's name, or its number when the system has no name for it.
func lookupName(cache *sync.Map, id uint32, lookup func(string) (string, error)) string {
	if name, ok := cache.Load(id); ok {
		return name.(string)
	}
	key := strconv.FormatUint(uint64(id), 10)
	name, err := lookup(key)
	if err != nil || name == "" {
		name = key
	}
	cache.Store(id, name)
	return name
}

// owners reads the owner and group from a local stat or from a NAS worker's reply.
func owners(info fs.FileInfo) (filesystem.Owner, bool) {
	switch sys := info.Sys().(type) {
	case *syscall.Stat_t:
		return filesystem.Owner{UID: sys.Uid, GID: sys.Gid}, true
	case filesystem.WorkerSys:
		if sys.Owner != nil {
			return *sys.Owner, true
		}
	}
	return filesystem.Owner{}, false
}

// processIdentity is the effective ids the kernel checks this process's own file access
// against.
func processIdentity() (Identity, bool) {
	groups, err := os.Getgroups()
	if err != nil {
		return Identity{}, false
	}
	identity := Identity{UID: uint32(os.Geteuid()), GID: uint32(os.Getegid()), Groups: make([]uint32, len(groups))}
	for i, gid := range groups {
		identity.Groups[i] = uint32(gid)
	}
	return identity, true
}

// ownership fills the owner and group, and the access and change times a local stat has.
func ownership(info fs.FileInfo, props *model.ItemProperties) {
	owner, ok := owners(info)
	if !ok {
		return
	}
	props.Owner = lookupName(&userNames, owner.UID, func(id string) (string, error) {
		account, err := user.LookupId(id)
		if err != nil {
			return "", err
		}
		return account.Username, nil
	})
	props.Group = lookupName(&groupNames, owner.GID, func(id string) (string, error) {
		group, err := user.LookupGroupId(id)
		if err != nil {
			return "", err
		}
		return group.Name, nil
	})
	if stat, ok := info.Sys().(*syscall.Stat_t); ok {
		accessed := time.Unix(int64(stat.Atim.Sec), int64(stat.Atim.Nsec)).UTC()
		changed := time.Unix(int64(stat.Ctim.Sec), int64(stat.Ctim.Nsec)).UTC()
		props.Accessed, props.Changed = &accessed, &changed
	}
}
