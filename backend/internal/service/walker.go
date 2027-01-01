package service

import (
	"context"
	"errors"
	"io/fs"
	"iter"
	"path/filepath"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// WalkEntry is one item discovered below a traversal root.
type WalkEntry struct {
	Path         string
	RelativePath string
	DirEntry     fs.DirEntry
	Metadata     fs.FileInfo
}

// WalkOptions controls generic filesystem traversal.
type WalkOptions struct {
	IncludeHidden  bool
	SkipUnreadable bool
	MaxEntries     int
	LoadMetadata   bool
	// IncludeSymlinks visits symlinks as entries without following them.
	IncludeSymlinks bool
	// Skipped, when set, hears of each entry or folder SkipUnreadable left out.
	Skipped func()
	// UnreadableFolder, when set, hears of each folder that cannot be listed,
	// and the walk goes on without the folder's items.
	UnreadableFolder func(path string, err error)
	// UnreadableEntry, when set, hears of each entry whose metadata cannot be
	// read, and the walk goes on without the entry or its items.
	UnreadableEntry func(path string, err error)
}

func (opts WalkOptions) skip() {
	if opts.Skipped != nil {
		opts.Skipped()
	}
}

// Walker provides one cancellation-aware traversal policy for services.
type Walker interface {
	Walk(ctx context.Context, root string, opts WalkOptions, visit func(WalkEntry) error) error
	WalkSeq(ctx context.Context, root string, opts WalkOptions) iter.Seq2[WalkEntry, error]
}

type filesystemWalker struct {
	fs filesystem.FS
}

func NewWalker(fsys filesystem.FS) Walker {
	return &filesystemWalker{fs: fsys}
}

// WalkSeq returns an iterator sequence over traversal entries (Go 1.23+ iter.Seq2).
func (w *filesystemWalker) WalkSeq(ctx context.Context, root string, opts WalkOptions) iter.Seq2[WalkEntry, error] {
	return func(yield func(WalkEntry, error) bool) {
		stopErr := errors.New("iteration stopped")
		err := w.Walk(ctx, root, opts, func(entry WalkEntry) error {
			if !yield(entry, nil) {
				return stopErr
			}
			return nil
		})
		if err != nil && !errors.Is(err, stopErr) {
			yield(WalkEntry{}, err)
		}
	}
}

func (w *filesystemWalker) Walk(
	ctx context.Context,
	root string,
	opts WalkOptions,
	visit func(WalkEntry) error,
) error {
	if opts.MaxEntries <= 0 {
		opts.MaxEntries = 100_000
	}
	visited := 0
	var walkDir func(string, string) error
	walkDir = func(currentPath, relativeBase string) error {
		if err := ctx.Err(); err != nil {
			return err
		}
		if visited >= opts.MaxEntries {
			return ErrDirectoryTooLarge
		}

		remaining := opts.MaxEntries - visited
		entries, truncated, err := w.fs.ReadDirLimit(currentPath, remaining)
		if err != nil {
			switch {
			case opts.UnreadableFolder != nil:
				opts.UnreadableFolder(currentPath, err)
				return nil
			case opts.SkipUnreadable:
				opts.skip()
				return nil
			}
			return err
		}
		if truncated {
			return ErrDirectoryTooLarge
		}

		for _, entry := range entries {
			if err := ctx.Err(); err != nil {
				return err
			}
			// Never expose or traverse the internal server Trash directory during archives, jobs, or properties walks.
			if entry.Name() == model.TrashStorageDirName {
				continue
			}
			if !opts.IncludeHidden && strings.HasPrefix(entry.Name(), ".") {
				continue
			}
			if entry.Type()&fs.ModeSymlink != 0 && !opts.IncludeSymlinks {
				continue
			}
			if opts.MaxEntries > 0 && visited >= opts.MaxEntries {
				return ErrDirectoryTooLarge
			}

			relativePath := filepath.Join(relativeBase, entry.Name())
			path := filepath.Join(currentPath, entry.Name())
			var metadata fs.FileInfo
			if opts.LoadMetadata {
				metadata, err = entry.Info()
				if err != nil {
					if opts.UnreadableEntry != nil {
						opts.UnreadableEntry(path, err)
						continue
					}
					if opts.SkipUnreadable {
						opts.skip()
						continue
					}
					return err
				}
			}
			visited++
			err = visit(WalkEntry{
				Path:         path,
				RelativePath: relativePath,
				DirEntry:     entry,
				Metadata:     metadata,
			})
			// As in filepath.WalkDir, fs.SkipDir from a folder leaves out its items.
			if errors.Is(err, fs.SkipDir) && entry.IsDir() {
				continue
			}
			if err != nil {
				return err
			}

			if entry.IsDir() {
				if err := walkDir(path, relativePath); err != nil {
					return err
				}
			}
		}

		return nil
	}

	return walkDir(root, "")
}
