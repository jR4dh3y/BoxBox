package model

import (
	"encoding/json"
	"fmt"
	"time"
)

// FileInfo represents metadata for a file or directory
type FileInfo struct {
	Name  string `json:"name"`
	Path  string `json:"path"`
	Size  int64  `json:"size"`
	IsDir bool   `json:"isDir"`
	// Link is set on a symlink whose target resolves inside its mount. The
	// other fields still describe the link itself. It sits in IsDir's padding,
	// so a listing of plain files costs no more for it.
	Link LinkTarget `json:"link,omitempty"`
	// Hidden is set on an entry its folder's .hidden file names. A dot name is hidden
	// without it; clients test the name themselves. Also in IsDir's padding.
	Hidden bool `json:"hidden,omitempty"`
	// InsideHidden is set on a search result inside a folder that is hidden, by a dot name
	// or its folder's .hidden, below the one searched: it shows and hides with that folder.
	InsideHidden bool      `json:"insideHidden,omitempty"`
	ModTime      time.Time `json:"modTime"`
	Permissions  string    `json:"permissions"`
	MimeType     string    `json:"mimeType,omitempty"`
}

// LinkTarget says what a symlink points to. On the wire it is {"isDir": bool},
// left out for NoLinkTarget.
type LinkTarget uint8

const (
	// NoLinkTarget is an entry that is not a link, or a link that dangles or
	// leaves its mount.
	NoLinkTarget LinkTarget = iota
	LinkToFile
	LinkToFolder
)

type linkTargetJSON struct {
	IsDir bool `json:"isDir"`
}

func (t LinkTarget) MarshalJSON() ([]byte, error) {
	switch t {
	case NoLinkTarget:
		return []byte("null"), nil
	case LinkToFile:
		return []byte(`{"isDir":false}`), nil
	case LinkToFolder:
		return []byte(`{"isDir":true}`), nil
	}
	return nil, fmt.Errorf("invalid link target %d", t)
}

// UnmarshalJSON reads a listing from another server, as desktop transfers do.
func (t *LinkTarget) UnmarshalJSON(data []byte) error {
	var target *linkTargetJSON
	if err := json.Unmarshal(data, &target); err != nil {
		return err
	}
	switch {
	case target == nil:
		*t = NoLinkTarget
	case target.IsDir:
		*t = LinkToFolder
	default:
		*t = LinkToFile
	}
	return nil
}

// FileList is every entry of one directory, unsorted
type FileList struct {
	Path  string     `json:"path"`
	Items []FileInfo `json:"items"`
}

// DriveStats represents disk usage statistics for a mount point
type DriveStats struct {
	Name       string  `json:"name"`
	Path       string  `json:"path"`
	Device     string  `json:"device,omitempty"`     // The underlying device (e.g., /dev/sda1)
	FSType     string  `json:"fsType,omitempty"`     // Filesystem type (e.g., ext4, ntfs)
	MountPoint string  `json:"mountPoint,omitempty"` // Actual mount point in the system
	TotalBytes uint64  `json:"totalBytes"`
	FreeBytes  uint64  `json:"freeBytes"`
	UsedBytes  uint64  `json:"usedBytes"`
	UsedPct    float64 `json:"usedPct"`
	ReadOnly   bool    `json:"readOnly"`
}

// DriveStatsResponse represents the response for drive stats endpoint
type DriveStatsResponse struct {
	Drives []DriveStats `json:"drives"`
}

// SystemDrive represents a filesystem/drive discovered from the system (via df)
type SystemDrive struct {
	Device     string  `json:"device"`           // The device name (e.g., /dev/sda1)
	MountPoint string  `json:"mountPoint"`       // Where it's mounted (e.g., /home)
	FSType     string  `json:"fsType,omitempty"` // Filesystem type (e.g., ext4, ntfs)
	TotalBytes uint64  `json:"totalBytes"`       // Total size in bytes
	UsedBytes  uint64  `json:"usedBytes"`        // Used space in bytes
	FreeBytes  uint64  `json:"freeBytes"`        // Available space in bytes
	UsedPct    float64 `json:"usedPct"`          // Percentage used
}

// SystemDrivesResponse represents the response for system drives endpoint
type SystemDrivesResponse struct {
	Drives []SystemDrive `json:"drives"`
}

// ItemProperties is what Properties shows of one item beyond its listing entry. Owner, group
// and the access and change times are left out where the platform does not tell them.
type ItemProperties struct {
	Path     string     `json:"path"`
	Owner    string     `json:"owner,omitempty"`
	Group    string     `json:"group,omitempty"`
	Accessed *time.Time `json:"accessed,omitempty"`
	Changed  *time.Time `json:"changed,omitempty"`
	// Permissions describes a single selected item only.
	Permissions *ItemPermissions `json:"permissions,omitempty"`
}

// ItemPermissions is an item's read, write and execute bits and whether this server may
// change them. Locked says why when Editable is false, and is empty otherwise.
type ItemPermissions struct {
	// Mode holds the permission bits only, 0 to 0o777; set-id and sticky bits are not shown
	// and never change.
	Mode uint32 `json:"mode"`
	// Runnable is true where execute means something: a folder, or a file that is marked
	// executable or starts like a program (#! or ELF).
	Runnable bool           `json:"runnable"`
	Editable bool           `json:"editable"`
	Locked   PermissionLock `json:"locked,omitempty"`
}

// PermissionLock is why an item's permissions cannot be changed.
type PermissionLock string

const (
	PermissionLockReadOnly PermissionLock = "readOnly"
	PermissionLockSymlink  PermissionLock = "symlink"
	// The kernel lets only the owner, or root, change a mode.
	PermissionLockNotOwner PermissionLock = "notOwner"
	// The item has set-group-ID and the acting identity is not in its group, so any change
	// would clear that bit.
	PermissionLockNotInGroup PermissionLock = "notInGroup"
)

// PropertiesResponse is the selection's items and everything they hold, folders walked.
type PropertiesResponse struct {
	Items   []ItemProperties `json:"items"`
	Files   int64            `json:"files"`
	Folders int64            `json:"folders"`
	Bytes   int64            `json:"bytes"`
	// False when the walk stopped at its limit, so the totals are a lower bound.
	Complete bool `json:"complete"`
}
