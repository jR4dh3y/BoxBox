package service

import (
	"context"
	"io/fs"
	"path/filepath"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/extract"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// catalogArea is part of an indexed folder one person may see, with the
// virtual path they reach it by. A member granted pictures/ sees rows of an
// indexed home/ folder under pictures/, not under home/Pictures/.
type catalogArea struct {
	catalog.Area
	folder  *indexedFolder
	virtual string
	real    string
}

// virtualOf maps a row's relative path into the person's virtual paths.
func (a catalogArea) virtualOf(rel string) string {
	rest := rel
	if a.Rel != "" {
		rest = strings.TrimPrefix(strings.TrimPrefix(rel, a.Rel), "/")
	}
	if rest == "" {
		return a.virtual
	}
	return a.virtual + "/" + rest
}

func (a catalogArea) holds(row catalog.Row) bool {
	return row.Folder == a.Folder && (a.Rel == "" || row.Rel == a.Rel || strings.HasPrefix(row.Rel, a.Rel+"/"))
}

// viewer answers catalog queries as one person. Every item it returns was
// just opened as that person, so a permission removed outside BoxBox hides
// the file, its words and its thumbnail at once.
type viewer struct {
	c        *CatalogService
	username string
	fs       filesystem.FS
	mounts   *mounts
	areas    []catalogArea
	readable map[string]bool
}

func (c *CatalogService) viewer(fsys filesystem.FS, username string) *viewer {
	v := &viewer{c: c, username: username, fs: fsys, mounts: newMounts(fsys, c.cfg.Mounts), readable: map[string]bool{}}
	all, roots := true, []string(nil)
	if c.cfg.Authorizer != nil {
		all, roots = c.cfg.Authorizer.VisibleRoots(username)
	}
	type grant struct{ virtual, real string }
	var grants []grant
	for _, r := range roots {
		if _, real, err := v.mounts.resolve(r, readExisting); err == nil {
			grants = append(grants, grant{virtual: r, real: real})
		}
	}
	for _, f := range c.folderList() {
		if f.realRoot() == "" {
			continue
		}
		_, real, err := v.mounts.resolve(f.Path, readExisting)
		if err != nil {
			continue
		}
		if all {
			v.areas = append(v.areas, catalogArea{Area: catalog.Area{Folder: f.ID}, folder: f, virtual: f.Path, real: real})
			continue
		}
		for _, g := range grants {
			switch {
			case within(g.real, real):
				rel, _ := filepath.Rel(g.real, real)
				v.areas = append(v.areas, catalogArea{Area: catalog.Area{Folder: f.ID}, folder: f, virtual: joinVirtual(g.virtual, filepath.ToSlash(rel)), real: real})
			case within(real, g.real):
				rel, _ := filepath.Rel(real, g.real)
				v.areas = append(v.areas, catalogArea{Area: catalog.Area{Folder: f.ID, Rel: filepath.ToSlash(rel)}, folder: f, virtual: g.virtual, real: g.real})
			}
		}
	}
	return v
}

func joinVirtual(base, rel string) string {
	if rel == "" || rel == "." {
		return base
	}
	return base + "/" + rel
}

// narrow keeps the areas inside a virtual folder, trimmed to it. covered
// reports that one area holds the whole folder.
func (v *viewer) narrow(virtualPath string) (areas []catalogArea, covered bool) {
	_, real, err := v.mounts.resolve(virtualPath, readExisting)
	if err != nil {
		return nil, false
	}
	for _, a := range v.areas {
		switch {
		case within(a.real, real):
			rel, _ := filepath.Rel(a.real, real)
			narrowed := a
			narrowed.Rel = joinRel(a.Rel, rel)
			narrowed.virtual, narrowed.real = model.NormalizeGrantPath(virtualPath), real
			return []catalogArea{narrowed}, true
		case within(real, a.real):
			areas = append(areas, a)
		}
	}
	return areas, false
}

// joinRel appends a filepath.Rel result to a relative catalog path.
func joinRel(base, rel string) string {
	if rel == "." || rel == "" {
		return base
	}
	return catalog.Join(base, filepath.ToSlash(rel))
}

func plainAreas(areas []catalogArea) []catalog.Area {
	list := make([]catalog.Area, len(areas))
	for i, a := range areas {
		list[i] = a.Area
	}
	return list
}

func areaFor(areas []catalogArea, row catalog.Row) (catalogArea, bool) {
	best, found := catalogArea{}, false
	for _, a := range areas {
		if a.holds(row) && (!found || len(a.Rel) > len(best.Rel)) {
			best, found = a, true
		}
	}
	return best, found
}

// sameRowFile reports whether an open file still matches the catalog row that
// produced its extracted text and derived details.
func sameRowFile(row catalog.Row, info fs.FileInfo) bool {
	if row.IsDir != info.IsDir() {
		return false
	}
	if row.IsDir {
		return true
	}
	if row.Size != info.Size() || row.ModTime.UnixNano() != info.ModTime().UnixNano() {
		return false
	}
	if id, ok := filesystem.IDOf(info); ok && (row.Device != 0 || row.Inode != 0) {
		if row.Device != id.Device || row.Inode != id.Inode {
			return false
		}
	}
	return true
}

// show checks that the person can open the row now, as BoxBox grants and as
// the filesystem allows, and that the opened file still matches the indexed
// version before returning its text or derived details.
func (v *viewer) show(row catalog.Row, area catalogArea) (model.CatalogItem, bool) {
	virtual := area.virtualOf(row.Rel)
	info, _, ok := v.open(virtual)
	if !ok {
		return model.CatalogItem{}, false
	}
	if !sameRowFile(row, info) {
		area.folder.markDirty(catalog.Parent(row.Rel))
		return model.CatalogItem{}, false
	}
	return catalogItem(row, virtual, info), true
}

// open resolves and opens a virtual path as the person.
func (v *viewer) open(virtual string) (fs.FileInfo, string, bool) {
	if authz := v.c.cfg.Authorizer; authz != nil && !authz.CanSeePath(v.username, virtual) {
		return nil, "", false
	}
	_, real, err := v.mounts.resolve(virtual, readExisting)
	if err != nil {
		return nil, "", false
	}
	if !v.canRead(filepath.Dir(real)) {
		return nil, "", false
	}
	file, err := v.fs.Open(real)
	if err != nil {
		return nil, "", false
	}
	info, err := file.Stat()
	_ = file.Close()
	if err != nil {
		return nil, "", false
	}
	return info, real, true
}

// canRead reports whether the person can list a folder, remembering answers
// for the rest of the request.
func (v *viewer) canRead(dir string) bool {
	if ok, seen := v.readable[dir]; seen {
		return ok
	}
	file, err := v.fs.Open(dir)
	ok := err == nil
	if ok {
		_ = file.Close()
	}
	v.readable[dir] = ok
	return ok
}

func catalogItem(row catalog.Row, virtual string, info fs.FileInfo) model.CatalogItem {
	item := model.CatalogItem{
		FileInfo: fileutil.ToFileInfo(row.Name, virtual, info),
		Kind:     row.Kind, Width: row.Width, Height: row.Height,
		DurationMs: row.Duration.Milliseconds(), Camera: row.Camera,
		Date: row.When.Format(model.LocalTimeLayout),
	}
	// A dot name is hidden without a mark; clients test the name themselves.
	item.Hidden = row.Hidden && !strings.HasPrefix(row.Name, ".")
	item.InsideHidden = row.InsideHidden
	if row.Taken != nil {
		item.TakenAt = row.Taken.Format(model.LocalTimeLayout)
	}
	return item
}

// plainItem describes a file the catalog has not read, from its stat alone.
func plainItem(info fs.FileInfo, virtual string) model.CatalogItem {
	return model.CatalogItem{
		FileInfo: fileutil.ToFileInfo(info.Name(), virtual, info),
		Kind:     extract.KindOf(info.Name(), info.IsDir()),
		Date:     catalog.Floating(info.ModTime()).Format(model.LocalTimeLayout),
	}
}

// item opens a virtual path as the person and describes it, with what the
// catalog read when the file is indexed.
func (v *viewer) item(ctx context.Context, virtual string) (model.CatalogItem, bool) {
	info, real, ok := v.open(virtual)
	if !ok {
		return model.CatalogItem{}, false
	}
	if row, _, found := v.lookup(ctx, real); found && sameRowFile(row, info) {
		return catalogItem(row, virtual, info), true
	}
	return plainItem(info, virtual), true
}

// lookup finds the catalog row of a file the person reaches by virtual path.
func (v *viewer) lookup(ctx context.Context, real string) (catalog.Row, catalogArea, bool) {
	for _, a := range v.areas {
		if !within(a.real, real) {
			continue
		}
		rel, err := filepath.Rel(a.real, real)
		if err != nil {
			continue
		}
		row, err := v.c.store.Lookup(ctx, a.Folder, joinRel(a.Rel, rel))
		if err == nil {
			return row, a, true
		}
	}
	return catalog.Row{}, catalogArea{}, false
}
