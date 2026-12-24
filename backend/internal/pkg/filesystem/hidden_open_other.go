//go:build !unix

package filesystem

// ReadHiddenList also checks the opened file's identity before reading.
const openHiddenListFlags = 0
