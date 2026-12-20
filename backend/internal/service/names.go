package service

import (
	"errors"
	"io/fs"
	"strconv"
	"strings"
	"unicode/utf8"
)

// maxNameCandidates bounds the search for a free name, so a folder full of
// numbered names fails instead of spinning.
const maxNameCandidates = 10_000

// basenameEnd is where the part of a name before its extension ends: the whole
// name for a folder or a dotfile, as in the web and desktop apps.
func basenameEnd(name string, isDir bool) int {
	if dot := strings.LastIndexByte(name, '.'); dot > 0 && !isDir {
		return dot
	}
	return len(name)
}

// numberedName is the nth choice for name: name itself, then "name 2", "name 3",
// ... with the number before the extension.
func numberedName(name string, isDir bool, n int) string {
	const maxBytes = 255
	number := ""
	if n > 1 {
		number = " " + strconv.Itoa(n)
	}
	end := basenameEnd(name, isDir)
	stem, ext := name[:end], name[end:]
	// An extension can itself consume the whole name. Keep the leading text then.
	if len(ext)+len(number)+utf8.UTFMax > maxBytes {
		stem, ext = name, ""
	}
	limit := maxBytes - len(number) - len(ext)
	if len(stem) > limit {
		for limit > 0 && !utf8.RuneStart(stem[limit]) {
			limit--
		}
		stem = stem[:limit]
	}
	return stem + number + ext
}

// claimUnusedName calls create with name, then "name 2", "name 3", ... until
// one does not already exist. create must fail with fs.ErrExist rather than
// replace an entry, so two callers never claim the same name.
func claimUnusedName(name string, isDir bool, create func(string) error) (string, error) {
	for n := 1; n <= maxNameCandidates; n++ {
		candidate := numberedName(name, isDir, n)
		err := create(candidate)
		if err == nil {
			return candidate, nil
		}
		if !errors.Is(err, fs.ErrExist) {
			return "", err
		}
	}
	return "", ErrPathExists
}
