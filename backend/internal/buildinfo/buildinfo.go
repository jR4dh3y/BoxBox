// Package buildinfo holds facts stamped into the binary at link time.
package buildinfo

// Version is `git describe --tags --dirty` (`v0.4.2-5-g7d06b2df`), or `v` plus
// VERSION without tags. Release builds set it with
// -ldflags "-X github.com/jR4dh3y/BoxBox/backend/internal/buildinfo.Version=...".
var Version = "dev"
