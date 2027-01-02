package service

import (
	"context"
	"errors"
	"fmt"
	"path"
	"sort"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// CatalogSearch is what the catalog adds to a search.
type CatalogSearch struct {
	Results []model.SearchResult
	// Covered means the whole searched folder is indexed and scanned, so
	// no folder-by-folder search is needed.
	Covered bool
	// Indexing lists indexed folders inside the search still being scanned.
	Indexing []string
	Meaning  model.MeaningState
}

const (
	maxCatalogResults = 500
	// meaningFloor and meaningSpread drop weak matches by meaning: below an
	// absolute score, or far below the best one.
	meaningFloor  = 0.28
	meaningSpread = 0.12
)

// Search finds files under a virtual folder by name, by the words inside
// them, and by meaning when a processor is on.
func (c *CatalogService) Search(ctx context.Context, fsys filesystem.FS, username, virtualPath, query string) (*CatalogSearch, error) {
	v := c.viewer(fsys, username)
	areas, covered := v.narrow(virtualPath)
	result := &CatalogSearch{Meaning: model.MeaningOff}
	if len(areas) == 0 {
		return result, nil
	}
	ready := true
	for _, a := range areas {
		if a.folder.describe(false).State.Kind != model.FolderReady {
			ready = false
			result.Indexing = append(result.Indexing, a.virtual)
		}
	}
	result.Covered = covered && ready
	words := catalog.Words(query)
	plain := plainAreas(areas)

	names, err := c.store.MatchNames(ctx, plain, words, true, maxCatalogResults)
	if err != nil {
		return nil, err
	}
	texts, err := c.store.MatchText(ctx, plain, words, true, 200)
	if err != nil {
		return nil, err
	}
	var meaning []catalog.VectorHit
	if hasVecs, err := c.store.HasVectors(ctx, plain, c.proc.vectorModel()); err == nil && hasVecs {
		vector, state := c.proc.embedQuery(ctx, username, query)
		result.Meaning = state
		if vector != nil {
			meaning, err = c.store.Nearest(ctx, plain, c.proc.vectorModel(), vector, true, meaningFloor, 60)
			if err != nil {
				return nil, err
			}
			if len(meaning) > 0 {
				cut := meaning[0].Score - meaningSpread
				kept := meaning[:0]
				for _, h := range meaning {
					if h.Score >= cut {
						kept = append(kept, h)
					}
				}
				meaning = kept
			}
		}
	}

	sort.SliceStable(names, func(i, j int) bool {
		ri, rj := nameRank(names[i].Name, words), nameRank(names[j].Name, words)
		if ri != rj {
			return ri < rj
		}
		if di, dj := strings.Count(names[i].Rel, "/"), strings.Count(names[j].Rel, "/"); di != dj {
			return di < dj
		}
		return strings.ToLower(names[i].Name) < strings.ToLower(names[j].Name)
	})

	// Text and meaning matches interleave by rank; names stay first.
	type candidate struct {
		id    int64
		match *model.SearchMatch
		score float64
	}
	var ranked []candidate
	for i, h := range texts {
		at := atMillis(h.At)
		ranked = append(ranked, candidate{id: h.FileID, score: 1 / float64(60+i),
			match: &model.SearchMatch{Kind: model.MatchText, Source: h.Source, Page: h.Page, AtMs: at, Snippet: snippetParts(h.Snippet)}})
	}
	for i, h := range meaning {
		ranked = append(ranked, candidate{id: h.FileID, score: 1 / float64(60+i),
			match: &model.SearchMatch{Kind: model.MatchMeaning, Source: h.Source, Page: h.Page, AtMs: atMillis(h.At)}})
	}
	sort.SliceStable(ranked, func(i, j int) bool { return ranked[i].score > ranked[j].score })
	ids := make([]int64, 0, len(ranked))
	for _, r := range ranked {
		ids = append(ids, r.id)
	}
	rows, err := c.store.Rows(ctx, ids)
	if err != nil {
		return nil, err
	}
	byID := map[int64]catalog.Row{}
	for _, row := range rows {
		byID[row.ID] = row
	}

	seen := map[int64]bool{}
	add := func(row catalog.Row, match *model.SearchMatch) {
		if seen[row.ID] || len(result.Results) >= maxCatalogResults {
			return
		}
		seen[row.ID] = true
		area, ok := areaFor(areas, row)
		if !ok {
			return
		}
		item, ok := v.show(row, area)
		if !ok {
			return
		}
		result.Results = append(result.Results, model.SearchResult{CatalogItem: item, Match: match})
	}
	for _, row := range names {
		add(row, &model.SearchMatch{Kind: model.MatchName})
	}
	for _, r := range ranked {
		if row, ok := byID[r.id]; ok {
			add(row, r.match)
		}
	}
	return result, nil
}

func atMillis(d time.Duration) *int64 {
	if d < 0 {
		return nil
	}
	ms := d.Milliseconds()
	return &ms
}

// snippetParts splits a snippet at the store's match markers.
func snippetParts(s string) []model.SnippetPart {
	var parts []model.SnippetPart
	for s != "" {
		start := strings.Index(s, catalog.MarkStart)
		if start < 0 {
			parts = append(parts, model.SnippetPart{Text: s})
			break
		}
		if start > 0 {
			parts = append(parts, model.SnippetPart{Text: s[:start]})
		}
		s = s[start+len(catalog.MarkStart):]
		end := strings.Index(s, catalog.MarkEnd)
		if end < 0 {
			parts = append(parts, model.SnippetPart{Text: s, Match: true})
			break
		}
		parts = append(parts, model.SnippetPart{Text: s[:end], Match: true})
		s = s[end+len(catalog.MarkEnd):]
	}
	return parts
}

// nameRank orders name matches: the whole name, then its start, then the
// start of a word in it, then anywhere.
func nameRank(name string, words []string) int {
	if len(words) == 0 {
		return 3
	}
	lower := strings.ToLower(name)
	base := strings.TrimSuffix(lower, path.Ext(lower))
	if query := strings.Join(words, " "); base == query || lower == query {
		return 0
	}
	first := words[0]
	for from := 0; from < len(lower); {
		i := strings.Index(lower[from:], first)
		if i < 0 {
			break
		}
		at := from + i
		if at == 0 {
			return 1
		}
		if before, _ := utf8.DecodeLastRuneInString(lower[:at]); !unicode.IsLetter(before) && !unicode.IsDigit(before) {
			return 2
		}
		from = at + 1
	}
	return 3
}

// CatalogPage is one page of a gallery or smart folder.
type CatalogPage struct {
	Items []model.CatalogItem
	Next  string
}

const maxPage = 500

// scoped returns the areas a query covers for this person.
func (v *viewer) scoped(scope []string) []catalogArea {
	if len(scope) == 0 {
		return v.areas
	}
	var areas []catalogArea
	for _, p := range scope {
		narrowed, _ := v.narrow(p)
		areas = append(areas, narrowed...)
	}
	return areas
}

// Query lists cataloged files matching q, newest first by default.
func (c *CatalogService) Query(ctx context.Context, fsys filesystem.FS, username string, q catalog.Query, cursor string, limit int) (CatalogPage, error) {
	if err := q.Validate(); err != nil {
		return CatalogPage{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	after, err := catalog.DecodeCursor(cursor)
	if err != nil {
		return CatalogPage{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	v := c.viewer(fsys, username)
	return v.page(ctx, v.scoped(q.Scope), q, after, limit)
}

// page lists q's rows in areas that the person can open now.
func (v *viewer) page(ctx context.Context, areas []catalogArea, q catalog.Query, after *catalog.Cursor, limit int) (CatalogPage, error) {
	limit = max(1, min(limit, maxPage))
	page := CatalogPage{Items: []model.CatalogItem{}}
	if len(areas) == 0 {
		return page, nil
	}
	now := time.Now()
	// Rows the person cannot open are skipped; keep reading until the page fills.
	for range 8 {
		need := limit - len(page.Items)
		if need <= 0 {
			break
		}
		rows, next, err := v.c.store.Select(ctx, plainAreas(areas), q, after, need, now)
		if err != nil {
			return CatalogPage{}, err
		}
		for _, row := range rows {
			if area, ok := areaFor(areas, row); ok {
				if item, ok := v.show(row, area); ok {
					page.Items = append(page.Items, item)
				}
			}
		}
		if next == nil {
			return page, nil
		}
		after = next
		if len(page.Items) >= limit {
			break
		}
	}
	page.Next = after.Encode()
	return page, nil
}

// Timeline counts matching files per month for the gallery's date rail.
// Counts follow BoxBox grants; files the filesystem hides still count.
func (c *CatalogService) Timeline(ctx context.Context, fsys filesystem.FS, username string, q catalog.Query) ([]catalog.MonthCount, error) {
	if err := q.Validate(); err != nil {
		return nil, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	v := c.viewer(fsys, username)
	areas := v.scoped(q.Scope)
	if len(areas) == 0 {
		return []catalog.MonthCount{}, nil
	}
	months, err := c.store.Timeline(ctx, plainAreas(areas), q, time.Now())
	if months == nil {
		months = []catalog.MonthCount{}
	}
	return months, err
}

// LibraryFolders lists the indexed folders, or the parts of them, username
// can see, for the gallery's folder choice and its empty states.
func (c *CatalogService) LibraryFolders(fsys filesystem.FS, username string) []model.LibraryFolder {
	v := c.viewer(fsys, username)
	paused := c.isPaused()
	list := make([]model.LibraryFolder, 0, len(v.areas))
	for _, a := range v.areas {
		state := a.folder.describe(paused).State
		state.Reason = ""
		list = append(list, model.LibraryFolder{Path: a.virtual, Name: path.Base(a.virtual), State: state})
	}
	sort.Slice(list, func(i, j int) bool { return list[i].Path < list[j].Path })
	return list
}

// coverSize is how many items a Library card shows.
const coverSize = 4

// smartFolder describes a smart folder with what its Library card shows:
// how many files match now and the first few the person can open.
func (v *viewer) smartFolder(ctx context.Context, f catalog.SmartFolder) (model.SmartFolder, error) {
	out := model.SmartFolder{ID: f.ID, Name: f.Name, Query: f.Query, Cover: []model.CatalogItem{}, CreatedAt: f.CreatedAt, UpdatedAt: f.UpdatedAt}
	areas := v.scoped(f.Query.Scope)
	if len(areas) == 0 {
		return out, nil
	}
	count, err := v.c.store.Count(ctx, plainAreas(areas), f.Query, time.Now())
	if err != nil {
		return out, err
	}
	first, err := v.page(ctx, areas, f.Query, nil, coverSize)
	if err != nil {
		return out, err
	}
	out.Count, out.Cover = count, first.Items[:min(len(first.Items), coverSize)]
	return out, nil
}

func validName(name string) (string, error) {
	name = strings.TrimSpace(name)
	if name == "" || len(name) > 120 || strings.ContainsFunc(name, unicode.IsControl) {
		return "", fmt.Errorf("%w: a name needs 1 to 120 characters", ErrCatalogInvalid)
	}
	return name, nil
}

func (c *CatalogService) SmartFolders(ctx context.Context, fsys filesystem.FS, username string) ([]model.SmartFolder, error) {
	list, err := c.store.SmartFolders(ctx, username)
	if err != nil {
		return nil, err
	}
	v := c.viewer(fsys, username)
	out := make([]model.SmartFolder, len(list))
	for i, f := range list {
		if out[i], err = v.smartFolder(ctx, f); err != nil {
			return nil, err
		}
	}
	return out, nil
}

func (c *CatalogService) CreateSmartFolder(ctx context.Context, fsys filesystem.FS, username, name string, q catalog.Query) (model.SmartFolder, error) {
	name, err := validName(name)
	if err != nil {
		return model.SmartFolder{}, err
	}
	if err := q.Validate(); err != nil {
		return model.SmartFolder{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	f, err := c.store.CreateSmartFolder(ctx, username, name, q)
	if err != nil {
		return model.SmartFolder{}, err
	}
	return c.viewer(fsys, username).smartFolder(ctx, f)
}

func (c *CatalogService) UpdateSmartFolder(ctx context.Context, fsys filesystem.FS, username, id string, name *string, q *catalog.Query) (model.SmartFolder, error) {
	if name != nil {
		clean, err := validName(*name)
		if err != nil {
			return model.SmartFolder{}, err
		}
		name = &clean
	}
	if q != nil {
		if err := q.Validate(); err != nil {
			return model.SmartFolder{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
		}
	}
	f, err := c.store.UpdateSmartFolder(ctx, username, id, name, q)
	if errors.Is(err, catalog.ErrNotFound) {
		return model.SmartFolder{}, ErrSmartFolderNotFound
	}
	if err != nil {
		return model.SmartFolder{}, err
	}
	return c.viewer(fsys, username).smartFolder(ctx, f)
}

func (c *CatalogService) DeleteSmartFolder(ctx context.Context, username, id string) error {
	if err := c.store.DeleteSmartFolder(ctx, username, id); errors.Is(err, catalog.ErrNotFound) {
		return ErrSmartFolderNotFound
	} else if err != nil {
		return err
	}
	return nil
}

// SmartFolderItems lists what a smart folder holds now.
func (c *CatalogService) SmartFolderItems(ctx context.Context, fsys filesystem.FS, username, id, cursor string, limit int) (model.SmartFolder, CatalogPage, error) {
	f, err := c.store.SmartFolder(ctx, username, id)
	if errors.Is(err, catalog.ErrNotFound) {
		return model.SmartFolder{}, CatalogPage{}, ErrSmartFolderNotFound
	}
	if err != nil {
		return model.SmartFolder{}, CatalogPage{}, err
	}
	after, err := catalog.DecodeCursor(cursor)
	if err != nil {
		return model.SmartFolder{}, CatalogPage{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	v := c.viewer(fsys, username)
	described, err := v.smartFolder(ctx, f)
	if err != nil {
		return model.SmartFolder{}, CatalogPage{}, err
	}
	page, err := v.page(ctx, v.scoped(f.Query.Scope), f.Query, after, limit)
	return described, page, err
}

func collectionOf(c catalog.Collection, cover []model.CatalogItem) model.Collection {
	return model.Collection{ID: c.ID, Name: c.Name, Count: c.Count, Cover: cover, CreatedAt: c.CreatedAt, UpdatedAt: c.UpdatedAt}
}

// collection describes a collection with what its Library card shows: the
// first few items the person can open, newest added first.
func (v *viewer) collection(ctx context.Context, meta catalog.Collection) (model.Collection, error) {
	paths, err := v.c.store.CollectionPaths(ctx, v.username, meta.ID)
	if err != nil {
		return model.Collection{}, notFoundCollection(err)
	}
	cover := []model.CatalogItem{}
	for _, p := range paths {
		if len(cover) == coverSize {
			break
		}
		if item, ok := v.item(ctx, p); ok {
			cover = append(cover, item)
		}
	}
	return collectionOf(meta, cover), nil
}

func (c *CatalogService) Collections(ctx context.Context, fsys filesystem.FS, username string) ([]model.Collection, error) {
	list, err := c.store.Collections(ctx, username)
	if err != nil {
		return nil, err
	}
	v := c.viewer(fsys, username)
	out := make([]model.Collection, len(list))
	for i, meta := range list {
		if out[i], err = v.collection(ctx, meta); err != nil {
			return nil, err
		}
	}
	return out, nil
}

const maxCollectionAdd = 1000

// checkPaths keeps the paths the person can open, normalized.
func (v *viewer) checkPaths(paths []string) ([]string, error) {
	if len(paths) > maxCollectionAdd {
		return nil, fmt.Errorf("%w: add at most %d items at once", ErrCatalogInvalid, maxCollectionAdd)
	}
	kept := make([]string, 0, len(paths))
	for _, p := range paths {
		clean := model.NormalizeGrantPath(p)
		if clean == "" {
			return nil, fmt.Errorf("%w: empty path", ErrCatalogInvalid)
		}
		if _, _, ok := v.open(clean); !ok {
			return nil, fmt.Errorf("%w: %s", ErrPathNotFound, clean)
		}
		kept = append(kept, clean)
	}
	return kept, nil
}

func (c *CatalogService) CreateCollection(ctx context.Context, fsys filesystem.FS, username, name string, paths []string) (model.Collection, error) {
	name, err := validName(name)
	if err != nil {
		return model.Collection{}, err
	}
	v := c.viewer(fsys, username)
	kept, err := v.checkPaths(paths)
	if err != nil {
		return model.Collection{}, err
	}
	created, err := c.store.CreateCollection(ctx, username, name, kept)
	if err != nil {
		return model.Collection{}, err
	}
	return v.collection(ctx, created)
}

func notFoundCollection(err error) error {
	if errors.Is(err, catalog.ErrNotFound) {
		return ErrCollectionNotFound
	}
	return err
}

func (c *CatalogService) RenameCollection(ctx context.Context, username, id, name string) error {
	name, err := validName(name)
	if err != nil {
		return err
	}
	return notFoundCollection(c.store.RenameCollection(ctx, username, id, name))
}

func (c *CatalogService) DeleteCollection(ctx context.Context, username, id string) error {
	return notFoundCollection(c.store.DeleteCollection(ctx, username, id))
}

func (c *CatalogService) AddToCollection(ctx context.Context, fsys filesystem.FS, username, id string, paths []string) (int, error) {
	kept, err := c.viewer(fsys, username).checkPaths(paths)
	if err != nil {
		return 0, err
	}
	added, err := c.store.AddToCollection(ctx, username, id, kept)
	return added, notFoundCollection(err)
}

func (c *CatalogService) RemoveFromCollection(ctx context.Context, username, id string, paths []string) (int, error) {
	clean := make([]string, 0, len(paths))
	for _, p := range paths {
		clean = append(clean, model.NormalizeGrantPath(p))
	}
	removed, err := c.store.RemoveFromCollection(ctx, username, id, clean)
	return removed, notFoundCollection(err)
}

// CollectionItems lists a collection's files the person can still open, and
// the paths of those that are gone or no longer reachable.
func (c *CatalogService) CollectionItems(ctx context.Context, fsys filesystem.FS, username, id string) (model.Collection, []model.CatalogItem, []string, error) {
	meta, err := c.store.Collection(ctx, username, id)
	if err != nil {
		return model.Collection{}, nil, nil, notFoundCollection(err)
	}
	paths, err := c.store.CollectionPaths(ctx, username, id)
	if err != nil {
		return model.Collection{}, nil, nil, notFoundCollection(err)
	}
	v := c.viewer(fsys, username)
	items, missing := []model.CatalogItem{}, []string{}
	for _, p := range paths {
		if item, ok := v.item(ctx, p); ok {
			items = append(items, item)
		} else {
			missing = append(missing, p)
		}
	}
	return collectionOf(meta, items[:min(len(items), coverSize)]), items, missing, nil
}
