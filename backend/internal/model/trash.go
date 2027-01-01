package model

import "time"

const (
	// DefaultTrashMaxBytes bounds server Trash per mount to 1 GiB by default.
	DefaultTrashMaxBytes int64 = 1024 * 1024 * 1024
	// DefaultTrashRetentionDays keeps trashed items for 30 days by default.
	DefaultTrashRetentionDays = 30
	// TrashStorageDirName is the reserved directory name excluded from all ordinary listings, search, indexing, and links.
	TrashStorageDirName = ".boxbox-trash"
)

// TrashPolicy configures bounded recovery for one storage mount.
type TrashPolicy struct {
	Enabled       bool  `json:"enabled"`
	MaxBytes      int64 `json:"maxBytes"`
	RetentionDays int   `json:"retentionDays"`
}

// DefaultTrashPolicy returns the default bounded Trash policy for a mount.
func DefaultTrashPolicy() TrashPolicy {
	return TrashPolicy{
		Enabled:       true,
		MaxBytes:      DefaultTrashMaxBytes,
		RetentionDays: DefaultTrashRetentionDays,
	}
}

// TrashPolicyPreview shows how changing a mount's Trash budget or retention affects currently retained items.
type TrashPolicyPreview struct {
	MountName      string `json:"mountName"`
	CurrentItems   int    `json:"currentItems"`
	CurrentBytes   int64  `json:"currentBytes"`
	EvictedItems   int    `json:"evictedItems"`
	EvictedBytes   int64  `json:"evictedBytes"`
	RemainingItems int    `json:"remainingItems"`
	RemainingBytes int64  `json:"remainingBytes"`
}

// TrashItem represents one retained item in server Trash.
type TrashItem struct {
	ID           string    `json:"id"`
	MountName    string    `json:"mountName"`
	OriginalPath string    `json:"originalPath"`
	Name         string    `json:"name"`
	IsDir        bool      `json:"isDir"`
	Size         int64     `json:"size"`
	DeletedBy    string    `json:"deletedBy"`
	DeletedAt    time.Time `json:"deletedAt"`
	ExpiresAt    time.Time `json:"expiresAt"`
}

// TrashRestoreConflict controls what happens if the original path already exists during restore.
type TrashRestoreConflict string

const (
	TrashConflictFail     TrashRestoreConflict = "fail"
	TrashConflictKeepBoth TrashRestoreConflict = "keep_both"
	TrashConflictReplace  TrashRestoreConflict = "replace"
)

// TrashMoveResult describes the outcome of moving one or more paths to server Trash.
type TrashMoveResult struct {
	Items               []TrashItem          `json:"items"`
	RecoveryUnavailable []TrashUnavailableOp `json:"recoveryUnavailable,omitempty"`
}

// TrashUnavailableOp explains why an item cannot be placed in bounded Trash and needs permanent deletion confirmation.
type TrashUnavailableOp struct {
	Path   string `json:"path"`
	Size   int64  `json:"size,omitempty"`
	Reason string `json:"reason"`
}

// TrashRestoreResult reports the restored virtual path after a Trash restore.
type TrashRestoreResult struct {
	ID           string `json:"id"`
	RestoredPath string `json:"restoredPath"`
	Renamed      bool   `json:"renamed"`
}
