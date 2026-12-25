package model

import "time"

// MountStatus describes the live accessibility of an authorized storage root or subfolder.
type MountStatus string

const (
	MountStatusAvailable        MountStatus = "available"
	MountStatusReadOnly         MountStatus = "read_only"
	MountStatusPermissionDenied MountStatus = "permission_denied"
	MountStatusUnavailable      MountStatus = "unavailable"
)

// StorageRootInfo describes one configured or discovered authorized storage root for owners.
type StorageRootInfo struct {
	Name         string       `json:"name"`
	Path         string       `json:"path"`
	Kind         string       `json:"kind"`
	ReadOnly     bool         `json:"readOnly"`
	AutoDiscover bool         `json:"autoDiscover"`
	Status       MountStatus  `json:"status"`
	StatusReason string       `json:"statusReason,omitempty"`
	CheckedAs    string       `json:"checkedAs"`
	Source       ConfigSource `json:"source"`
	Locked       bool         `json:"locked"`
	ConfigHint   string       `json:"configHint,omitempty"`
	Conflict     string       `json:"conflict,omitempty"`
	TrashPolicy  TrashPolicy  `json:"trashPolicy"`
	TotalBytes   uint64       `json:"totalBytes,omitempty"`
	UsedBytes    uint64       `json:"usedBytes,omitempty"`
	FreeBytes    uint64       `json:"freeBytes,omitempty"`
}

// StorageSubfolderEntry describes one lazy subfolder under an authorized root.
type StorageSubfolderEntry struct {
	Name         string      `json:"name"`
	Path         string      `json:"path"`     // virtual path, e.g. Media/Photos
	FullPath     string      `json:"fullPath"` // real path for disambiguation when needed
	Status       MountStatus `json:"status"`
	StatusReason string      `json:"statusReason,omitempty"`
	ReadOnly     bool        `json:"readOnly"`
	HasChildren  bool        `json:"hasChildren"`
}

// StorageOverviewResponse is returned by GET /api/v1/storage.
type StorageOverviewResponse struct {
	Roots         []StorageRootInfo `json:"roots"`
	CheckedAs     string            `json:"checkedAs"`
	InContainer   bool              `json:"inContainer"`
	NASEnabled    bool              `json:"nasEnabled"`
	Conflicts     []ConfigConflict  `json:"conflicts"`
	LastRescanAt  time.Time         `json:"lastRescanAt"`
	RescanVersion uint64            `json:"rescanVersion"`
}

// StorageRescanResponse reports what changed during an atomic rescan of authorized roots.
type StorageRescanResponse struct {
	Overview StorageOverviewResponse `json:"overview"`
	Added    []string                `json:"added"`
	Removed  []string                `json:"removed"`
	Updated  []string                `json:"updated"`
	Summary  string                  `json:"summary"`
}

// MissingDriveRequest asks the server to diagnose why an expected folder or drive is missing.
type MissingDriveRequest struct {
	ExpectedPath string `json:"expectedPath"`
	HostPath     string `json:"hostPath,omitempty"`
	MountName    string `json:"mountName,omitempty"`
	ReadOnly     bool   `json:"readOnly,omitempty"`
}

// DiagnosticFinding separates one category of missing-drive diagnosis.
type DiagnosticFinding struct {
	Category string `json:"category"` // "permissions" | "container_bind" | "nested_mount" | "uncertainty"
	Title    string `json:"title"`
	Status   string `json:"status"` // "likely" | "possible" | "ok" | "uncertain"
	Summary  string `json:"summary"`
	Details  string `json:"details,omitempty"`
}

// MissingDriveDiagnostic gives non-privileged, copyable guidance for an operator.
type MissingDriveDiagnostic struct {
	ExpectedPath   string              `json:"expectedPath"`
	HostPath       string              `json:"hostPath"`
	MountName      string              `json:"mountName"`
	CheckedAs      string              `json:"checkedAs"`
	InContainer    bool                `json:"inContainer"`
	PathStatus     MountStatus         `json:"pathStatus"`
	StatusReason   string              `json:"statusReason,omitempty"`
	Findings       []DiagnosticFinding `json:"findings"`
	ComposePreview string              `json:"composePreview"`
	ConfigPreview  string              `json:"configPreview"`
	NextSteps      []string            `json:"nextSteps"`
}
