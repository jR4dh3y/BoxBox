package model

import "time"

// RecentFile is a file the account opened, saved or uploaded, and when it last did.
type RecentFile struct {
	FileInfo
	UsedAt time.Time `json:"usedAt"`
}

// RecentFilesResponse lists recently used files, newest first.
type RecentFilesResponse struct {
	Files []RecentFile `json:"files"`
}

// RecentFilesRequest records files as used; the last path is the newest.
type RecentFilesRequest struct {
	Paths []string `json:"paths"`
}
