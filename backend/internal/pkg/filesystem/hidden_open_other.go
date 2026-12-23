//go:build !unix

package filesystem

// openHiddenListFlags has no flags to add here; ReadHiddenList's Lstat refuses a link.
const openHiddenListFlags = 0
