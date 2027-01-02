// Package service provides business logic for the file manager.
package service

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"path/filepath"
	"sort"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/extract"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// Search service errors
var ErrEmptyQuery = errors.New("search query cannot be empty")

// SearchService defines the search operations service interface
type SearchService interface {
	// Search matches names by walking a directory.
	Search(ctx context.Context, path, query string) ([]model.FileInfo, error)
	// Find answers from the catalog where folders are indexed, by name, by
	// the words inside files and by meaning, and walks the rest for names.
	Find(ctx context.Context, path, query string) (*SearchOutcome, error)
}

// SearchOutcome is a search's results and where they came from.
type SearchOutcome struct {
	Results  []model.SearchResult
	Coverage model.SearchCoverage
	// Indexing lists indexed folders in the search still being scanned.
	Indexing []string
	Meaning  model.MeaningState
}

// searchService implements SearchService
type searchService struct {
	fs      filesystem.FS
	mounts  *mounts
	authz   Authorizer
	walker  Walker
	catalog *CatalogService
}

// SearchServiceConfig holds configuration for the search service
type SearchServiceConfig struct {
	MountPoints []model.MountPoint
	Mounts      func() []model.MountPoint
	Authorizer  Authorizer
	// Catalog answers searches inside indexed folders; nil walks everything.
	Catalog *CatalogService
}

// NewSearchService creates a new search service
func NewSearchService(fsys filesystem.FS, cfg SearchServiceConfig) SearchService {
	mountList := cfg.Mounts
	if mountList == nil {
		mountList = fixedMounts(cfg.MountPoints)
	}
	return &searchService{
		fs:      fsys,
		mounts:  newMounts(fsys, mountList),
		authz:   cfg.Authorizer,
		walker:  NewWalker(fsys),
		catalog: cfg.Catalog,
	}
}

const (
	maxSearchQueryLen = 500
	maxWalkWords      = 8
)

// Find searches the catalog first. Unless it covers the whole folder, a walk
// matches names everywhere, so search works while indexing is off or not done.
func (s *searchService) Find(ctx context.Context, path, query string) (*SearchOutcome, error) {
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, ErrEmptyQuery
	}
	if len(query) > maxSearchQueryLen {
		return nil, fmt.Errorf("%w: search query is longer than %d bytes", ErrInvalidOperation, maxSearchQueryLen)
	}
	outcome := &SearchOutcome{Coverage: model.CoverageNames, Meaning: model.MeaningOff, Results: []model.SearchResult{}, Indexing: []string{}}
	seen := map[string]bool{}
	if s.catalog != nil {
		found, err := s.catalog.Search(ctx, s.fs, authcontext.Username(ctx), path, query)
		if err != nil {
			return nil, err
		}
		outcome.Meaning, outcome.Results = found.Meaning, append(outcome.Results, found.Results...)
		outcome.Indexing = append(outcome.Indexing, found.Indexing...)
		for _, r := range found.Results {
			seen[r.Path] = true
		}
		if found.Covered {
			outcome.Coverage = model.CoverageCatalog
			return outcome, nil
		}
		if len(found.Results) > 0 || len(found.Indexing) > 0 {
			outcome.Coverage = model.CoveragePartial
		}
	}
	walked, err := s.Search(ctx, path, query)
	if err != nil {
		return nil, err
	}
	rawWords := catalog.Words(query)
	checkWords := uniqueWords(rawWords)
	names := []model.SearchResult{}
	for _, item := range walked {
		if seen[item.Path] || !hasEveryWord(item.Name, checkWords) {
			continue
		}
		names = append(names, model.SearchResult{CatalogItem: walkedItem(item), Match: &model.SearchMatch{Kind: model.MatchName}})
	}
	sort.SliceStable(names, func(i, j int) bool { return nameRank(names[i].Name, rawWords) < nameRank(names[j].Name, rawWords) })
	outcome.Results = append(names, outcome.Results...)
	return outcome, nil
}

// hasEveryWord checks that every lowercased word appears in name, ignoring case.
// Non-ASCII names are lowercased once instead of once per word.
func hasEveryWord(name string, words []string) bool {
	if !isASCII(name) {
		lower := strings.ToLower(name)
		for _, w := range words {
			if !strings.Contains(lower, w) {
				return false
			}
		}
		return true
	}
	for _, w := range words {
		if !containsFold(name, w) {
			return false
		}
	}
	return true
}

// uniqueWords deduplicates words and orders the longest first so the most
// selective word rejects non-matching names first.
func uniqueWords(words []string) []string {
	if len(words) <= 1 {
		return words
	}
	seen := make(map[string]struct{}, len(words))
	unique := make([]string, 0, len(words))
	for _, w := range words {
		if _, ok := seen[w]; ok {
			continue
		}
		seen[w] = struct{}{}
		unique = append(unique, w)
	}
	sort.SliceStable(unique, func(i, j int) bool { return len(unique[i]) > len(unique[j]) })
	return unique
}

func walkedItem(item model.FileInfo) model.CatalogItem {
	return model.CatalogItem{
		FileInfo: item,
		Kind:     extract.KindOf(item.Name, item.IsDir),
		Date:     catalog.Floating(item.ModTime).Format(model.LocalTimeLayout),
	}
}

// Search performs a recursive case-insensitive search within a directory
func (s *searchService) Search(ctx context.Context, path, query string) ([]model.FileInfo, error) {
	// Validate query is not empty or oversized
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, ErrEmptyQuery
	}
	if len(query) > maxSearchQueryLen {
		return nil, fmt.Errorf("%w: search query is longer than %d bytes", ErrInvalidOperation, maxSearchQueryLen)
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

	// Perform a bounded recursive search using WalkSeq iterator. Check at most
	// maxWalkWords distinct longest words before counting toward maxSearchResults
	// so multi-word queries do not miss late matches or burn unbounded CPU.
	words := uniqueWords(catalog.Words(query))
	if len(words) > maxWalkWords {
		words = words[:maxWalkWords]
	}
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
		if len(words) > 0 {
			if !hasEveryWord(name, words) {
				continue
			}
		} else if !containsFold(name, queryLower) {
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
