package service

import (
	"context"
	"errors"
	"fmt"
	"io/fs"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// executeChmod applies a folder's permission bits to everything inside it, by modeBelow.
// Deepest entries go first, so a folder that loses execute changes after what it holds. An
// item the kernel will not change for this identity, or would change only by clearing its
// set-group-ID bit, or a folder that cannot be read, counts in Skipped instead of failing the
// job, as does a folder on a read-only mount, whose items the walk leaves out.
func (s *jobService) executeChmod(ctx context.Context, job *model.Job) error {
	root := jobSourcePath(job)
	info, err := s.fs.Lstat(root)
	if err != nil {
		return err
	}
	if info.Mode()&fs.ModeSymlink != 0 {
		return ErrLinkMode
	}
	if !info.IsDir() {
		return ErrNotDirectory
	}
	skipped := 0
	var manifest []WalkEntry
	options := WalkOptions{
		IncludeHidden: true, LoadMetadata: true, IncludeSymlinks: true, SkipUnreadable: true,
		Skipped: func() { skipped++ },
	}
	err = s.walker.Walk(ctx, root, options, func(entry WalkEntry) error {
		if entry.DirEntry.IsDir() && s.mounts.requireWritablePath(entry.Path, false) != nil {
			skipped++
			return fs.SkipDir
		}
		manifest = append(manifest, entry)
		return nil
	})
	if err != nil {
		return err
	}
	perm := fs.FileMode(job.Mode)
	for index := len(manifest) - 1; index >= 0; index-- {
		if err := ctx.Err(); err != nil {
			return err
		}
		entry := manifest[index]
		if wanted, ok := modeBelow(perm, entry.Metadata); ok && entry.Metadata.Mode().Perm() != wanted {
			_, err := changeMode(s.fs, s.mounts, s.identity, entry.Path, entry.Metadata, wanted)
			switch {
			// Gone, or replaced, since the walk.
			case err == nil, errors.Is(err, fs.ErrNotExist), errors.Is(err, ErrPathNotFound):
			// Refused, outside the item's set-group-ID group, or reached through a link swapped
			// in during the walk, perhaps into a read-only mount.
			case errors.Is(err, fs.ErrPermission), errors.Is(err, ErrPermissionDenied), errors.Is(err, ErrLinkMode),
				errors.Is(err, ErrNotInItemGroup):
				skipped++
			// Not foreseen, so stop before the kernel clears the bit on more folders.
			case errors.Is(err, ErrSharedGroupCleared):
				return fmt.Errorf("%s: %w", entry.RelativePath, err)
			// Nothing else on that file system will change either.
			case errors.Is(err, ErrReadOnlyFilesystem):
				return ErrReadOnlyFilesystem
			default:
				return err
			}
		}
		s.updateProgress(job, (len(manifest)-index)*100/len(manifest))
	}
	s.updateJobIf(job, func(job *model.Job) bool {
		job.Skipped = skipped
		return true
	})
	return nil
}
