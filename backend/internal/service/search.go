// Package service provides business logic for the file manager.
package service

import (
	"context"
	"errors"
	"io/fs"
	"path/filepath"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// Search service errors
var ErrEmptyQuery = errors.New("search query cannot be empty")

// SearchService defines the search operations service interface
type SearchService interface {
	// Search performs a recursive search within a directory
	Search(ctx context.Context, path, query string) ([]model.FileInfo, error)
}

// searchService implements SearchService
type searchService struct {
	fs     filesystem.FS
	mounts *mounts
	authz  Authorizer
	walker Walker
}

// SearchServiceConfig holds configuration for the search service
type SearchServiceConfig struct {
	MountPoints []model.MountPoint
	Mounts      func() []model.MountPoint
	Authorizer  Authorizer
}

// NewSearchService creates a new search service
func NewSearchService(fsys filesystem.FS, cfg SearchServiceConfig) SearchService {
	mountList := cfg.Mounts
	if mountList == nil {
		mountList = fixedMounts(cfg.MountPoints)
	}
	return &searchService{
		fs:     fsys,
		mounts: newMounts(fsys, mountList),
		authz:  cfg.Authorizer,
		walker: NewWalker(fsys),
	}
}

// Search performs a recursive case-insensitive search within a directory
func (s *searchService) Search(ctx context.Context, path, query string) ([]model.FileInfo, error) {
	// Validate query is not empty
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, ErrEmptyQuery
	}

	// Resolve the path to filesystem path
	_, fsPath, err := s.mounts.resolve(path, readExisting)
	if err != nil {
		return nil, err
	}
	username := authcontext.Username(ctx)
	if s.authz != nil {
		if err := s.authz.CheckPath(ctx, username, path, fsPath, ActionView); err != nil {
			return nil, err
		}
	}

	// Check if path exists and is a directory
	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	if !info.IsDir() {
		return nil, ErrNotDirectory
	}

	// Perform a bounded recursive search using WalkSeq iterator
	queryLower := strings.ToLower(query)
	results := make([]model.FileInfo, 0, 64)
	const maxSearchResults = 1000
	// Each folder's .hidden, read once for the first entry that needs it.
	var listed map[string]map[string]struct{}
	listedIn := func(folder string) map[string]struct{} {
		names, read := listed[folder]
		if !read {
			names = filesystem.HiddenNames(s.fs, folder)
			if listed == nil {
				listed = make(map[string]map[string]struct{})
			}
			listed[folder] = names
		}
		return names
	}
	// Folders below path that are hidden or inside one. The walk reaches a folder before
	// what it holds, so a result's folder is known by the time the result is.
	var hiddenFolders map[string]struct{}

	for entry, err := range s.walker.WalkSeq(ctx, fsPath, WalkOptions{
		IncludeHidden:  true,
		SkipUnreadable: true,
	}) {
		if err != nil {
			return nil, err
		}
		if len(results) >= maxSearchResults {
			break
		}
		name := entry.DirEntry.Name()
		if IsTrashReservedPath(entry.RelativePath) || name == model.TrashStorageDirName {
			continue
		}
		folder := filepath.Dir(entry.Path)
		_, inside := hiddenFolders[folder]
		if entry.DirEntry.IsDir() && (inside || strings.HasPrefix(name, ".") || isListed(listedIn(folder), name)) {
			if hiddenFolders == nil {
				hiddenFolders = make(map[string]struct{})
			}
			hiddenFolders[entry.Path] = struct{}{}
		}
		if !containsFold(name, queryLower) {
			continue
		}
		virtualPath := filepath.ToSlash(filepath.Join(path, entry.RelativePath))
		if s.authz != nil && !s.authz.CanSeePath(username, virtualPath) {
			continue
		}
		info, err := entry.DirEntry.Info()
		if err != nil {
			continue
		}
		item := fileutil.ToFileInfo(info.Name(), virtualPath, info)
		item.Hidden = isListed(listedIn(folder), item.Name)
		item.InsideHidden = inside
		results = append(results, item)
	}

	return results, nil
}

func isListed(names map[string]struct{}, name string) bool {
	_, listed := names[name]
	return listed
}
