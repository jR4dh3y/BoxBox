package service

import (
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
)

// StorageDrive describes one mounted partition, independent of its BoxBox grants.
type StorageDrive struct {
	Device     string `json:"device"`
	MountPoint string `json:"mountPoint"`
	FSType     string `json:"fsType"`
	ReadOnly   bool   `json:"readOnly"`
	TotalBytes uint64 `json:"totalBytes"`
	FreeBytes  uint64 `json:"freeBytes"`
}

// StorageDrives reads the mount namespace visible to this server.
func StorageDrives() ([]StorageDrive, error) {
	mounts, err := readHostMounts()
	if err != nil {
		return nil, err
	}
	drives := []StorageDrive{}
	for _, m := range mountedPartitions(mounts) {
		usage, err := partitionUsage(m.path)
		if err != nil {
			continue
		}
		drives = append(drives, StorageDrive{Device: m.source, MountPoint: m.path, FSType: m.fstype, ReadOnly: m.readOnly, TotalBytes: usage.Total, FreeBytes: usage.Free})
	}
	return drives, nil
}

func mountedPartitions(mounts []hostMount) []hostMount {
	var result []hostMount
	seen := make(map[string]bool)
	for _, m := range mounts {
		// A directory bind shares its parent's device but has a different filesystem root.
		if m.root != "/" && m.root != m.subvolume {
			continue
		}
		key := m.device
		if m.fstype == "btrfs" {
			// Each subvolume has a different major:minor on the same disk.
			key = m.source
		}
		if !strings.HasPrefix(m.source, "/dev/") || config.VirtualFilesystems[m.fstype] ||
			strings.HasPrefix(m.source, "/dev/loop") || strings.HasPrefix(m.source, "/dev/ram") || strings.HasPrefix(m.source, "/dev/zram") ||
			m.path == "/boot" || strings.HasPrefix(m.path, "/boot/") || m.path == "/efi" || seen[key] {
			continue
		}
		if visible := visibleMountAt(mounts, m.path); visible == nil || visible.id != m.id {
			continue
		}
		seen[key] = true
		result = append(result, m)
	}
	return result
}
