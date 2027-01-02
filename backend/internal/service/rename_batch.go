package service

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"path"
	"path/filepath"
	"strings"
	"unicode/utf8"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/extract"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// BatchRename is one item of a bulk rename: a file or folder and the name it
// gets in the same folder.
type BatchRename struct {
	Path string `json:"path"`
	Name string `json:"name"`
}

// BatchRenameStatus says what happens, or happened, to one item.
type BatchRenameStatus string

const (
	RenameReady     BatchRenameStatus = "ready"
	RenameDone      BatchRenameStatus = "renamed"
	RenameUnchanged BatchRenameStatus = "unchanged"
	// RenameTaken means another item already has the new name.
	RenameTaken BatchRenameStatus = "taken"
	// RenameDuplicate means two items of this rename would get the same name.
	RenameDuplicate BatchRenameStatus = "duplicate"
	RenameInvalid   BatchRenameStatus = "invalid"
	RenameDenied    BatchRenameStatus = "denied"
	RenameMissing   BatchRenameStatus = "missing"
	// RenameFailed means the rename stopped and every item went back.
	RenameFailed BatchRenameStatus = "failed"
)

type BatchRenameResult struct {
	Path    string            `json:"path"`
	Name    string            `json:"name"`
	NewPath string            `json:"newPath"`
	Status  BatchRenameStatus `json:"status"`
	Message string            `json:"message,omitempty"`
}

// ErrBatchRenameBlocked means some items cannot be renamed, so none were.
var ErrBatchRenameBlocked = errors.New("some items cannot be renamed")

const maxBatchRename = 5000

// ValidEntryName reports why a name cannot be used for a file, or "".
func ValidEntryName(name string) string {
	switch {
	case name == "":
		return "A name is required."
	case name == "." || name == "..":
		return "This name is reserved."
	case strings.ContainsAny(name, "/\x00"):
		return "A name cannot contain / or NUL."
	case len(name) > 255:
		return "This name is longer than 255 bytes."
	case !utf8.ValidString(name):
		return "This name is not valid text."
	case name != strings.TrimRight(name, " "):
		return "A name cannot end with a space."
	}
	return ""
}

type renamePlan struct {
	result                  BatchRenameResult
	from, to, temp, current string
	mountPath               string
	isTarget                bool
}

// RenameBatch checks every item, then renames them all or none. A name that
// another item of the batch gives up is free, so swaps and shifted numbers
// work: those items move through a temporary name first.
func (s *fileService) RenameBatch(ctx context.Context, items []BatchRename, apply bool) ([]BatchRenameResult, error) {
	if len(items) == 0 || len(items) > maxBatchRename {
		return nil, fmt.Errorf("%w: rename 1 to %d items at once", ErrInvalidOperation, maxBatchRename)
	}
	plans := make([]*renamePlan, len(items))
	sources := map[string]int{}
	targets := map[string]int{}
	blocked := false
	for i, item := range items {
		plan := &renamePlan{result: BatchRenameResult{Path: item.Path, Name: item.Name, Status: RenameReady}}
		plans[i] = plan
		fail := func(status BatchRenameStatus, message string) {
			plan.result.Status, plan.result.Message = status, message
			blocked = true
		}
		if message := ValidEntryName(item.Name); message != "" {
			fail(RenameInvalid, message)
			continue
		}
		clean := model.NormalizeGrantPath(item.Path)
		if clean == "" || !strings.Contains(clean, "/") {
			fail(RenameInvalid, "A drive cannot be renamed here.")
			continue
		}
		plan.result.Path = clean
		plan.result.NewPath = path.Join(path.Dir(clean), item.Name)
		_, from, err := s.resolveAuth(ctx, clean, writeEntry, ActionEdit)
		switch {
		case errors.Is(err, ErrPathNotFound) || errors.Is(err, fs.ErrNotExist):
			fail(RenameMissing, "This item is gone.")
			continue
		case err != nil:
			fail(RenameDenied, "You cannot rename this item.")
			continue
		}
		if err := s.mounts.requireWritablePath(from, true); err != nil {
			fail(RenameDenied, "This folder is read-only.")
			continue
		}
		toMount, to, err := s.resolveAuth(ctx, plan.result.NewPath, writeMaybeMissingEntry, ActionEdit)
		if err != nil {
			if IsTrashReservedPath(plan.result.NewPath) || isMalformedPath(err) || errors.Is(err, ErrPathNotFound) {
				fail(RenameInvalid, "This name is reserved.")
			} else {
				fail(RenameDenied, "You cannot rename to this name.")
			}
			continue
		}
		if err := s.mounts.requireWritablePath(to, true); err != nil {
			fail(RenameDenied, "This folder is read-only.")
			continue
		}
		if filepath.Dir(to) != filepath.Dir(from) {
			fail(RenameInvalid, "Items must stay in the same folder.")
			continue
		}
		plan.from, plan.to, plan.current, plan.mountPath = from, to, from, toMount.Path
		if plan.from == plan.to {
			plan.result.Status = RenameUnchanged
			continue
		}
		if other, seen := sources[plan.from]; seen {
			fail(RenameDuplicate, "This item is listed twice.")
			plans[other].result.Status = RenameDuplicate
			continue
		}
		sources[plan.from] = i
		if other, seen := targets[plan.to]; seen {
			fail(RenameDuplicate, "Another item gets this name.")
			plans[other].result.Status, plans[other].result.Message = RenameDuplicate, "Another item gets this name."
			continue
		}
		targets[plan.to] = i
	}
	// Reject selections that rename both a folder and an item inside it,
	// since moving the parent invalidates the child's path and result.
	for _, plan := range plans {
		if plan.result.Status != RenameReady {
			continue
		}
		for dir := filepath.Dir(plan.from); ; dir = filepath.Dir(dir) {
			if parentIdx, nested := sources[dir]; nested && plans[parentIdx].result.Status == RenameReady {
				plan.result.Status = RenameInvalid
				plan.result.Message = "Rename this item separately from its parent folder."
				blocked = true
				break
			}
			parent := filepath.Dir(dir)
			if parent == dir {
				break
			}
		}
	}
	// A taken name is fine when the item holding it is renamed away in the batch.
	for _, plan := range plans {
		if plan.result.Status != RenameReady {
			continue
		}
		if _, err := s.fs.Lstat(plan.to); err == nil {
			if _, moving := sources[plan.to]; !moving || plans[sources[plan.to]].result.Status != RenameReady {
				plan.result.Status, plan.result.Message = RenameTaken, "An item with this name already exists."
				blocked = true
			}
		}
	}
	// Check symlinks at their proposed final names before applying.
	for _, plan := range plans {
		if plan.result.Status != RenameReady {
			continue
		}
		if err := requireLinkWithinMountAt(s.fs, plan.from, plan.mountPath, plan.to); err != nil {
			plan.result.Status = RenameInvalid
			switch {
			case errors.Is(err, ErrLinkNamesItself):
				plan.result.Message = "A link cannot point to itself."
			case errors.Is(err, ErrLinkLeavesMount):
				plan.result.Message = "A link cannot point outside its drive."
			default:
				plan.result.Message = "This link cannot be renamed here."
			}
			blocked = true
		}
	}
	if blocked {
		return results(plans), ErrBatchRenameBlocked
	}
	if !apply {
		return results(plans), nil
	}
	for _, plan := range plans {
		if _, ok := targets[plan.from]; ok && plan.result.Status == RenameReady {
			plan.isTarget = true
		}
	}
	return s.applyRenames(plans)
}

func results(plans []*renamePlan) []BatchRenameResult {
	out := make([]BatchRenameResult, len(plans))
	for i, plan := range plans {
		out[i] = plan.result
	}
	return out
}

func tempName(dir string) string {
	var b [6]byte
	_, _ = rand.Read(b[:])
	return filepath.Join(dir, ".boxbox-rename-"+hex.EncodeToString(b[:]))
}

// applyRenames moves items whose names other items take to temporary names
// first, then every item to its new name. Any failure attempts to restore
// every item and reports the actual remaining paths if a restore fails.
func (s *fileService) applyRenames(plans []*renamePlan) ([]BatchRenameResult, error) {
	type step struct {
		plan     *renamePlan
		from, to string
	}
	var done []step
	undo := func() bool {
		partial := false
		for i := len(done) - 1; i >= 0; i-- {
			if err := s.fs.RenameNoReplace(done[i].to, done[i].from); err != nil {
				partial = true
				continue
			}
			done[i].plan.current = done[i].from
		}
		return partial
	}
	move := func(plan *renamePlan, from, to string) error {
		if err := s.fs.RenameNoReplace(from, to); err != nil {
			return err
		}
		plan.current = to
		done = append(done, step{plan: plan, from: from, to: to})
		return nil
	}
	fail := func(plan *renamePlan, err error) ([]BatchRenameResult, error) {
		partial := undo()
		for _, p := range plans {
			if p.result.Status != RenameReady {
				continue
			}
			p.result.Status = RenameFailed
			if p.current == p.from {
				p.result.NewPath = p.result.Path
			} else {
				actualBase := filepath.Base(p.current)
				p.result.NewPath = path.Join(path.Dir(p.result.Path), actualBase)
				p.result.Message = fmt.Sprintf("Could not restore this item; it remains at %s.", actualBase)
			}
		}
		if partial {
			if plan.current == plan.from {
				plan.result.Message = "Renaming stopped here, and some items could not be restored to their old names."
			}
		} else {
			plan.result.Message = "Renaming stopped here, and every item kept its old name."
			switch {
			case errors.Is(err, fs.ErrExist):
				plan.result.Message = "An item with this name appeared while renaming. Every item kept its old name."
			case errors.Is(err, ErrLinkNamesItself):
				plan.result.Message = "A link cannot point to itself. Every item kept its old name."
			case errors.Is(err, ErrLinkLeavesMount):
				plan.result.Message = "A link cannot point outside its drive. Every item kept its old name."
			}
		}
		return results(plans), fmt.Errorf("%w: %v", ErrBatchRenameBlocked, err)
	}
	for _, plan := range plans {
		if plan.isTarget {
			plan.temp = tempName(filepath.Dir(plan.from))
			if err := move(plan, plan.from, plan.temp); err != nil {
				return fail(plan, err)
			}
		}
	}
	for _, plan := range plans {
		if plan.result.Status != RenameReady {
			continue
		}
		from := plan.from
		if plan.temp != "" {
			from = plan.temp
		}
		if err := move(plan, from, plan.to); err != nil {
			return fail(plan, err)
		}
	}
	// Re-check symlinks in place in case a target changed during the batch.
	for _, plan := range plans {
		if plan.result.Status != RenameReady {
			continue
		}
		if err := requireLinkWithinMountAt(s.fs, plan.to, plan.mountPath, plan.to); err != nil {
			return fail(plan, err)
		}
	}
	for _, plan := range plans {
		if plan.result.Status == RenameReady {
			plan.result.Status = RenameDone
		}
	}
	return results(plans), nil
}

// ContentCheck says what a file's contents are, and whether its extension
// claims something else.
type ContentCheck struct {
	Path string `json:"path"`
	// Type names what the contents are, such as "a JPEG image"; empty when unknown.
	Type       string   `json:"type,omitempty"`
	MimeType   string   `json:"mimeType,omitempty"`
	Extensions []string `json:"extensions,omitempty"`
	Mismatch   bool     `json:"mismatch"`
}

const maxContentChecks = 2000

// ContentTypes reads each file's first bytes to find extensions that do not
// match the contents.
func (s *fileService) ContentTypes(ctx context.Context, paths []string) ([]ContentCheck, error) {
	if len(paths) == 0 || len(paths) > maxContentChecks {
		return nil, fmt.Errorf("%w: check 1 to %d files at once", ErrInvalidOperation, maxContentChecks)
	}
	checks := make([]ContentCheck, 0, len(paths))
	header := make([]byte, 4096)
	for _, p := range paths {
		check := ContentCheck{Path: p}
		file, info, err := s.OpenFile(ctx, p)
		if err != nil {
			checks = append(checks, check)
			continue
		}
		n, _ := io.ReadFull(file, header)
		_ = file.Close()
		if detected, ok := extract.Sniff(header[:n]); ok {
			check.Type, check.MimeType, check.Extensions = detected.Name, detected.Mime, detected.Extensions
			_, check.Mismatch = extract.Mismatch(info.Name, header[:n])
		}
		checks = append(checks, check)
	}
	return checks, nil
}
