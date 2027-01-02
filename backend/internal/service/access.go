package service

import (
	"context"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// AccessAction is a specific file operation enforced against user roles, grants, and direct shares.
type AccessAction int

const (
	ActionView AccessAction = iota
	ActionDownload
	ActionUpload
	ActionEdit
	ActionDelete
	ActionManage
	ActionShare
)

// Authorizer enforces per-user folder and item access across every server surface.
type Authorizer interface {
	// IsOwner reports whether username holds the owner role.
	IsOwner(username string) bool
	// CheckPath returns nil when username may perform action on virtualPath (and its resolved real path).
	CheckPath(ctx context.Context, username, virtualPath, realPath string, action AccessAction) error
	// CanSeePath reports whether username may see virtualPath inside a listing or search result.
	CanSeePath(username, virtualPath string) bool
	// FilterMounts returns the virtual roots visible to username for overview/sidebar listing.
	// Owners see all configured mounts; members see only their granted roots/folders.
	FilterMounts(username string, all []model.MountPoint) []model.MountPoint
	// EffectiveCapabilities returns the capabilities username holds on virtualPath, capped by readOnly.
	EffectiveCapabilities(username, virtualPath string, readOnly bool) (model.GrantCapabilities, bool)
	// VisibleRoots lists the virtual paths username may see at and below: every
	// folder grant and direct share. all reports that username sees every mount.
	// Callers still check CanSeePath for each item they show.
	VisibleRoots(username string) (all bool, roots []string)
}

// IsTrashReservedPath reports whether any path segment refers to BoxBox's internal bounded Trash directory.
// Retained content must stay invisible to ordinary listings, search, indexing, jobs, and share links.
// Fast-paths to zero allocations for ordinary paths that do not contain the reserved segment.
func IsTrashReservedPath(p string) bool {
	if !strings.Contains(p, model.TrashStorageDirName) {
		return false
	}
	const target = model.TrashStorageDirName
	for start := 0; start < len(p); {
		end := start
		for end < len(p) && p[end] != '/' && p[end] != '\\' {
			end++
		}
		if p[start:end] == target {
			return true
		}
		start = end + 1
	}
	return false
}
