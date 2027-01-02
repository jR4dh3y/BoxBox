//go:build !linux

package filesystem

// MountType is unknown off Linux.
func MountType(string) string { return "" }
