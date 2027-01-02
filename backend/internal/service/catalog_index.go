package service

import (
	"context"
	"errors"
	"io/fs"
	"path"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/rs/zerolog/log"
	"github.com/spf13/afero"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/extract"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/watch"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// indexedFolder is one indexed folder at run time: where it is, how it is
// watched, and what is waiting to be read again.
type indexedFolder struct {
	catalog.Folder
	c *CatalogService

	mu        sync.Mutex
	state     model.CatalogFolderStateKind
	reason    string
	seen      int
	watchMode model.CatalogWatch
	fs        filesystem.FS
	root      string
	rootTime  time.Time
	dirty     map[string]bool
	trees     map[string]bool
	moves     []catalogMove
	movedFrom map[uint32]string
	full      bool
	// handledMoves records moves BoxBox already applied to saved collections
	// so late kernel watcher events do not replay them (especially swaps).
	handledMoves map[catalogMove]time.Time
	handledPaths map[string]time.Time

	inotify *watch.Inotify
	watches map[int]string
	watched map[string]int

	kick   chan struct{}
	cancel context.CancelFunc
	done   chan struct{}
}

type catalogMove struct{ from, to string }

func newIndexedFolder(f catalog.Folder) *indexedFolder {
	return &indexedFolder{Folder: f, state: model.FolderIndexing, kick: make(chan struct{}, 1), full: true}
}

func (c *CatalogService) startFolder(id int64) {
	f, ok := c.folder(id)
	if !ok || c.ctx == nil {
		return
	}
	ctx, cancel := context.WithCancel(c.ctx)
	f.mu.Lock()
	f.c, f.cancel, f.done = c, cancel, make(chan struct{})
	f.mu.Unlock()
	c.wg.Go(func() {
		defer close(f.done)
		f.run(ctx)
	})
}

func (f *indexedFolder) stop() {
	f.mu.Lock()
	cancel, done := f.cancel, f.done
	f.mu.Unlock()
	if cancel != nil {
		cancel()
		<-done
	}
}

func (f *indexedFolder) describe(paused bool) model.CatalogFolder {
	f.mu.Lock()
	defer f.mu.Unlock()
	view := model.CatalogFolder{
		ID: f.ID, Path: f.Path, Name: filepath.Base(f.Path), AddedBy: f.AddedBy, AddedAt: f.AddedAt, ReadContents: f.ReadContents,
		State: model.CatalogFolderState{Kind: f.state, Reason: f.reason}, Watch: f.watchMode, Consent: []catalog.DataKind{},
	}
	if f.state == model.FolderIndexing {
		view.State.Seen = f.seen
	}
	if paused && f.state != model.FolderUnavailable {
		view.State = model.CatalogFolderState{Kind: model.FolderPaused}
	}
	if view.Watch.Kind == "" {
		view.Watch.Kind = model.WatchLive
	}
	return view
}

func (f *indexedFolder) realRoot() string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.root
}

func (f *indexedFolder) setReadContents(read bool) {
	f.mu.Lock()
	f.ReadContents = read
	f.mu.Unlock()
}

func (f *indexedFolder) readsContents() bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.ReadContents
}

// relOf maps a virtual path inside this folder to its relative path.
func (f *indexedFolder) relOf(virtualPath string) (string, bool) {
	clean := model.NormalizeGrantPath(virtualPath)
	switch {
	case clean == f.Path:
		return "", true
	case strings.HasPrefix(clean, f.Path+"/"):
		return strings.TrimPrefix(clean, f.Path+"/"), true
	}
	return "", false
}

func (f *indexedFolder) virtualOf(rel string) string {
	if rel == "" {
		return f.Path
	}
	return f.Path + "/" + rel
}

func (f *indexedFolder) poke() {
	select {
	case f.kick <- struct{}{}:
	default:
	}
}

func (f *indexedFolder) requestScan() {
	f.mu.Lock()
	f.full = true
	f.mu.Unlock()
	f.poke()
}

func (f *indexedFolder) markDirty(dir string) {
	f.mu.Lock()
	if f.dirty == nil {
		f.dirty = map[string]bool{}
	}
	f.dirty[dir] = true
	f.mu.Unlock()
	f.poke()
}

func (f *indexedFolder) setState(state model.CatalogFolderStateKind, reason string) {
	f.mu.Lock()
	changed := f.state != state || f.reason != reason
	f.state, f.reason = state, reason
	if state != model.FolderIndexing {
		f.seen = 0
	}
	f.mu.Unlock()
	if changed {
		f.c.statusChanged()
	}
}

// run keeps the folder in the catalog until ctx ends: it reconnects when the
// folder is unavailable, catches up with a full scan, then follows changes.
func (f *indexedFolder) run(ctx context.Context) {
	defer f.closeWatch()
	for ctx.Err() == nil {
		if err := f.connect(ctx); err != nil {
			f.setState(model.FolderUnavailable, unavailableReason(err))
			if !f.wait(ctx, f.c.cfg.PollEvery) {
				return
			}
			continue
		}
		if err := f.follow(ctx); err != nil && ctx.Err() == nil {
			log.Warn().Err(err).Str("folder", f.Path).Msg("Indexed folder became unavailable")
			f.setState(model.FolderUnavailable, unavailableReason(err))
			f.closeWatch()
			if !f.wait(ctx, 30*time.Second) {
				return
			}
		}
	}
}

func unavailableReason(err error) string {
	switch {
	case errors.Is(err, ErrNoFileAccess):
		return "The account that added this folder has no NAS identity."
	case errors.Is(err, fs.ErrPermission), errors.Is(err, ErrPermissionDenied):
		return "Permission denied."
	case errors.Is(err, fs.ErrNotExist), errors.Is(err, ErrPathNotFound), errors.Is(err, ErrMountPointNotFound):
		return "The folder is missing. Reconnect its drive."
	case errors.Is(err, filesystem.ErrWorkerUnavailable):
		return "File access is temporarily unavailable."
	}
	return "The folder cannot be read."
}

// wait sleeps for d or until poked, and reports whether to go on.
func (f *indexedFolder) wait(ctx context.Context, d time.Duration) bool {
	timer := time.NewTimer(d)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		return false
	case <-f.kick:
		return true
	case <-timer.C:
		return true
	}
}

// Statfs types of filesystems other machines write to, whose changes local
// inotify never sees.
var remoteFilesystems = map[int64]bool{
	0x6969: true, 0x517b: true, 0xff534d42: true, 0xfe534d42: true, 0x65735546: true,
	0x01021997: true, 0x00c36400: true, 0x73757245: true, 0x5346414f: true, 0x564c: true,
	0x01161970: true, 0x7461636f: true, 0x0bd00bd0: true, 0x47504653: true,
}

// networkMounts are mount types where reading a file moves it over a
// network: shares, and FUSE mounts of other machines and cloud storage.
// Local FUSE filesystems such as mergerfs are not among them.
var networkMounts = map[string]bool{
	"nfs": true, "nfs4": true, "cifs": true, "smb3": true, "smbfs": true, "afs": true, "ceph": true, "davfs": true,
	"fuse.rclone": true, "fuse.sshfs": true, "fuse.s3fs": true, "fuse.gcsfuse": true, "fuse.goofys": true,
	"fuse.geesefs": true, "fuse.blobfuse": true, "fuse.blobfuse2": true, "fuse.mountpoint-s3": true,
	"fuse.juicefs": true, "fuse.onedriver": true, "fuse.google-drive-ocamlfuse": true, "fuse.ceph-fuse": true,
	"fuse.glusterfs": true, "fuse.seaweedfs": true, "fuse.smbnetfs": true, "fuse.curlftpfs": true,
	"fuse.gvfsd-fuse": true,
}

// readsContentsByDefault decides a new folder's contents setting when the
// owner leaves it out. On network mounts reading contents downloads every
// file, so those start with names only; Baloo leaves them out entirely.
func readsContentsByDefault(root string) bool {
	return !networkMounts[filesystem.MountType(root)]
}

// expectedWatch is how the kernel can report a folder's changes, before an
// inotify instance is made for it.
func expectedWatch(fsys filesystem.FS, root string) model.CatalogWatch {
	watching, ok := fsys.(filesystem.Watching)
	if !ok {
		return model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollUnsupported}
	}
	kind, err := watching.FilesystemType(root)
	switch {
	case err != nil:
		return model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollUnsupported}
	case remoteFilesystems[kind]:
		return model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollNetwork}
	}
	return model.CatalogWatch{Kind: model.WatchLive}
}

// connect resolves the folder as the account that added it and decides how
// to follow its changes.
func (f *indexedFolder) connect(ctx context.Context) error {
	fsys, err := f.c.cfg.Files(f.AddedBy)
	if err != nil {
		return err
	}
	_, root, err := newMounts(fsys, f.c.cfg.Mounts).resolve(f.Path, readExisting)
	if err != nil {
		return err
	}
	info, err := fsys.Stat(root)
	if err != nil {
		return err
	}
	if !info.IsDir() {
		return ErrNotDirectory
	}
	mode := expectedWatch(fsys, root)
	var notify *watch.Inotify
	if mode.Kind == model.WatchLive {
		n, err := watch.New()
		switch {
		case err == nil:
			notify = n
		case errors.Is(err, watch.ErrLimit):
			mode = model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollLimit}
		default:
			mode = model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollUnsupported}
		}
	}
	f.mu.Lock()
	f.fs, f.root, f.rootTime, f.watchMode = fsys, root, info.ModTime(), mode
	f.inotify, f.watches, f.watched = notify, map[int]string{}, map[string]int{}
	f.full = true
	f.mu.Unlock()
	if notify != nil {
		f.c.wg.Go(func() {
			defer notify.Release()
			if err := notify.Run(f.events); err != nil && ctx.Err() == nil {
				log.Warn().Err(err).Str("folder", f.Path).Msg("Stopped watching an indexed folder")
			}
		})
	}
	return nil
}

func (f *indexedFolder) closeWatch() {
	f.mu.Lock()
	notify := f.inotify
	f.inotify = nil
	f.mu.Unlock()
	if notify != nil {
		_ = notify.Close()
	}
}

// follow catches up with a full scan, then applies changes as they arrive.
func (f *indexedFolder) follow(ctx context.Context) error {
	poll := time.NewTicker(f.c.cfg.PollEvery)
	defer poll.Stop()
	deep := time.NewTicker(24 * time.Hour)
	defer deep.Stop()
	for {
		if !f.c.isPaused() {
			if err := f.apply(ctx); err != nil {
				return err
			}
		}
		select {
		case <-ctx.Done():
			return nil
		case <-f.kick:
			// Let a burst of changes, such as a copy, arrive before reading them.
			select {
			case <-ctx.Done():
				return nil
			case <-time.After(300 * time.Millisecond):
			}
		case <-poll.C:
			if f.polling() && !f.c.isPaused() {
				if err := f.poll(ctx); err != nil {
					return err
				}
			}
		case <-deep.C:
			// Edits in place do not change a folder's time; read everything daily.
			if f.polling() {
				f.requestScan()
			}
		}
	}
}

func (f *indexedFolder) polling() bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.watchMode.Kind == model.WatchPolling
}

// apply runs a requested full scan, or the moves and folders changes marked.
func (f *indexedFolder) apply(ctx context.Context) error {
	f.mu.Lock()
	full, dirty, trees, moves := f.full, f.dirty, f.trees, f.moves
	f.full, f.dirty, f.trees, f.moves = false, nil, nil, nil
	f.mu.Unlock()
	if full {
		f.setState(model.FolderIndexing, "")
		if err := f.scan(ctx, "", false, true); err != nil {
			return err
		}
		if err := f.c.store.SetFolderState(ctx, f.ID, catalog.FolderState{ScannedAt: time.Now(), Complete: true}); err != nil {
			return err
		}
		f.setState(model.FolderReady, "")
		f.c.changed()
		return nil
	}
	for _, m := range moves {
		f.moveWatches(m.from, m.to)
		dirty = remapPathSet(dirty, m.from, m.to)
		trees = remapPathSet(trees, m.from, m.to)
		if err := f.c.store.Move(ctx, f.ID, m.from, m.to); err != nil {
			return err
		}
		if !isTempRenameRel(m.from) && !isTempRenameRel(m.to) && !f.consumeHandledMove(m) {
			if err := f.c.store.MovePaths(ctx, f.virtualOf(m.from), f.virtualOf(m.to)); err != nil {
				return err
			}
		}
	}
	dirs := make([]string, 0, len(dirty))
	for dir := range dirty {
		dirs = append(dirs, dir)
	}
	// Parents first, so a new folder's listing exists before its contents.
	sort.Slice(dirs, func(i, j int) bool { return strings.Count(dirs[i], "/") < strings.Count(dirs[j], "/") })
	for _, dir := range dirs {
		if err := f.scan(ctx, dir, f.hiddenAt(ctx, dir), false); err != nil {
			if dir == "" {
				return err
			}
			// The folder went away between the event and now; its parent's
			// listing removes it.
			f.markDirty(catalog.Parent(dir))
		}
	}
	for tree := range trees {
		_ = f.scan(ctx, tree, f.hiddenAt(ctx, tree), true)
	}
	if len(moves)+len(dirs)+len(trees) > 0 {
		f.c.changed()
	}
	return nil
}

// hiddenAt reports whether the folder at rel is hidden or inside a hidden one.
func (f *indexedFolder) hiddenAt(ctx context.Context, rel string) bool {
	if rel == "" {
		return false
	}
	row, err := f.c.store.Lookup(ctx, f.ID, rel)
	return err == nil && (row.Hidden || row.InsideHidden)
}

type scanDir struct {
	rel    string
	hidden bool
}

// scan reconciles dir and, when deep, every folder below it. A shallow scan
// still descends into folders it sees for the first time.
func (f *indexedFolder) scan(ctx context.Context, dir string, hidden, deep bool) error {
	queue := []scanDir{{rel: dir, hidden: hidden}}
	for len(queue) > 0 {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if f.c.isPaused() {
			f.requestScan()
			return nil
		}
		next := queue[0]
		queue = queue[1:]
		entries, err := f.list(next)
		if err != nil {
			if next.rel == dir {
				return err
			}
			continue
		}
		result, err := f.c.store.Reconcile(ctx, f.ID, next.rel, entries)
		if err != nil {
			return err
		}
		if len(result.Changed) > 0 {
			f.c.wakeDetails()
		} else {
			for _, h := range result.Hidden {
				if !h.Inside {
					f.c.wakeDetails()
					break
				}
			}
		}
		f.watch(next.rel)
		f.mu.Lock()
		f.seen += len(entries)
		f.mu.Unlock()
		fresh := map[string]bool{}
		for _, rel := range result.NewDirs {
			fresh[rel] = true
		}
		for _, e := range entries {
			if e.IsDir && (deep || fresh[e.Rel]) {
				queue = append(queue, scanDir{rel: e.Rel, hidden: e.Hidden || e.InsideHidden})
			}
		}
		if f.seen%2000 < len(entries) {
			f.c.statusChanged()
		}
	}
	return nil
}

// list reads one folder's entries as the indexing account.
func (f *indexedFolder) list(dir scanDir) ([]catalog.Entry, error) {
	f.mu.Lock()
	fsys, root := f.fs, f.root
	f.mu.Unlock()
	real := filepath.Join(root, filepath.FromSlash(dir.rel))
	items, err := fsys.ReadDir(real)
	if err != nil {
		return nil, err
	}
	listed := filesystem.HiddenNames(fsys, real)
	entries := make([]catalog.Entry, 0, len(items))
	for _, item := range items {
		name := item.Name()
		if item.Type()&fs.ModeSymlink != 0 || name == ".hidden" {
			continue
		}
		rel := catalog.Join(dir.rel, name)
		if f.c.excluded(f.virtualOf(rel), name) {
			continue
		}
		info, err := item.Info()
		if err != nil || !(info.Mode().IsRegular() || info.IsDir()) {
			continue
		}
		_, inList := listed[name]
		e := catalog.Entry{
			Folder: f.ID, Rel: rel, Name: name, IsDir: info.IsDir(), Size: info.Size(), ModTime: info.ModTime(),
			Kind: extract.KindOf(name, info.IsDir()), Hidden: strings.HasPrefix(name, ".") || inList, InsideHidden: dir.hidden,
		}
		if e.IsDir {
			e.Size = 0
		}
		if id, ok := filesystem.IDOf(info); ok {
			e.Device, e.Inode = id.Device, id.Inode
		}
		entries = append(entries, e)
	}
	return entries, nil
}

// watch adds an inotify watch for a folder, falling back to polling the whole
// folder when the kernel refuses more.
func (f *indexedFolder) watch(rel string) {
	f.mu.Lock()
	notify, fsys, root := f.inotify, f.fs, f.root
	_, already := f.watched[rel]
	f.mu.Unlock()
	if notify == nil || already {
		return
	}
	watching, ok := fsys.(filesystem.Watching)
	if !ok {
		return
	}
	wd, err := watching.AddWatch(notify.File(), filepath.Join(root, filepath.FromSlash(rel)), watch.Mask)
	if err != nil {
		if watch.IsLimit(err) {
			log.Warn().Str("folder", f.Path).Msg("The system's limit on watched folders is reached; checking this folder on a timer")
			f.mu.Lock()
			f.watchMode = model.CatalogWatch{Kind: model.WatchPolling, Reason: model.PollLimit}
			f.inotify = nil
			f.mu.Unlock()
			_ = notify.Close()
			f.c.statusChanged()
		}
		return
	}
	f.mu.Lock()
	if old, ok := f.watched[rel]; ok && old != wd {
		delete(f.watches, old)
	}
	f.watches[wd] = rel
	f.watched[rel] = wd
	f.mu.Unlock()
}

// moveWatches updates inotify watch paths for a renamed directory and any
// watched descendants so future events scan the new subtree.
func (f *indexedFolder) moveWatches(from, to string) {
	if from == "" || to == "" || from == to {
		return
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if len(f.watches) == 0 {
		return
	}
	prefix := from + "/"
	type remap struct {
		wd          int
		oldRel, rel string
	}
	var updates []remap
	for wd, rel := range f.watches {
		switch {
		case rel == from:
			updates = append(updates, remap{wd: wd, oldRel: rel, rel: to})
		case strings.HasPrefix(rel, prefix):
			updates = append(updates, remap{wd: wd, oldRel: rel, rel: to + rel[len(from):]})
		}
	}
	for _, u := range updates {
		if f.watched[u.oldRel] == u.wd {
			delete(f.watched, u.oldRel)
		}
	}
	for _, u := range updates {
		f.watches[u.wd] = u.rel
		f.watched[u.rel] = u.wd
	}
}

func remapPathSet(paths map[string]bool, from, to string) map[string]bool {
	if len(paths) == 0 || from == "" || to == "" || from == to {
		return paths
	}
	prefix := from + "/"
	out := make(map[string]bool, len(paths))
	for p := range paths {
		switch {
		case p == from:
			out[to] = true
		case strings.HasPrefix(p, prefix):
			out[to+p[len(from):]] = true
		default:
			out[p] = true
		}
	}
	return out
}

func isTempRenameRel(rel string) bool {
	base := path.Base(rel)
	return strings.HasPrefix(base, ".boxbox-rename-") ||
		strings.HasPrefix(base, ".boxbox-incoming-") ||
		strings.HasPrefix(base, ".boxbox-replacing-")
}

const handledMoveTTL = 15 * time.Second

func (f *indexedFolder) suppressMoves(moves []catalogMove, batch bool) {
	now := time.Now()
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.handledMoves == nil {
		f.handledMoves = map[catalogMove]time.Time{}
	}
	for k, at := range f.handledMoves {
		if now.Sub(at) > handledMoveTTL {
			delete(f.handledMoves, k)
		}
	}
	for k, at := range f.handledPaths {
		if now.Sub(at) > handledMoveTTL {
			delete(f.handledPaths, k)
		}
	}
	for _, m := range moves {
		f.handledMoves[m] = now
		if batch {
			if f.handledPaths == nil {
				f.handledPaths = map[string]time.Time{}
			}
			f.handledPaths[m.from] = now
			f.handledPaths[m.to] = now
		}
	}
}

func (f *indexedFolder) consumeHandledMove(m catalogMove) bool {
	now := time.Now()
	f.mu.Lock()
	defer f.mu.Unlock()
	if at, ok := f.handledMoves[m]; ok {
		delete(f.handledMoves, m)
		if now.Sub(at) <= handledMoveTTL {
			return true
		}
	}
	if atFrom, ok := f.handledPaths[m.from]; ok && now.Sub(atFrom) <= handledMoveTTL {
		if atTo, ok := f.handledPaths[m.to]; ok && now.Sub(atTo) <= handledMoveTTL {
			return true
		}
	}
	return false
}

var errStaleRow = errors.New("catalog row no longer matches the file on disk")

// openRow resolves and opens a cataloged file with the same mount and folder
// confinement checks used for file requests, and verifies the opened file
// still matches the queued row.
func (f *indexedFolder) openRow(row catalog.Row) (afero.File, fs.FileInfo, error) {
	f.mu.Lock()
	fsys, root := f.fs, f.root
	f.mu.Unlock()
	if fsys == nil || root == "" {
		return nil, nil, filesystemUnavailable
	}
	resolvedRoot, err := fsys.EvalSymlinks(root)
	if err != nil {
		return nil, nil, err
	}
	_, resolved, err := newMounts(fsys, f.c.cfg.Mounts).resolve(f.virtualOf(row.Rel), readExisting)
	if err != nil {
		return nil, nil, err
	}
	expected := filepath.Join(resolvedRoot, filepath.FromSlash(row.Rel))
	if resolved != expected || !pathWithinRoot(resolvedRoot, resolved) {
		return nil, nil, ErrPermissionDenied
	}
	linfo, err := fsys.Lstat(expected)
	if err != nil {
		return nil, nil, err
	}
	if linfo.Mode()&fs.ModeSymlink != 0 || !linfo.Mode().IsRegular() {
		return nil, nil, ErrPermissionDenied
	}
	file, err := fsys.Open(resolved)
	if err != nil {
		return nil, nil, err
	}
	if err := verifyOpenFileWithinRoot(fsys, resolvedRoot, file); err != nil {
		_ = file.Close()
		return nil, nil, err
	}
	if actual, deleted, ok := openFilePath(file); ok && (deleted || actual != resolved) {
		_ = file.Close()
		return nil, nil, ErrPermissionDenied
	}
	info, err := file.Stat()
	if err != nil {
		_ = file.Close()
		return nil, nil, err
	}
	if !info.Mode().IsRegular() || !sameRowFile(row, info) {
		_ = file.Close()
		f.markDirty(catalog.Parent(row.Rel))
		return nil, nil, errStaleRow
	}
	return file, info, nil
}

// events turns kernel events into folders to read again.
func (f *indexedFolder) events(events []watch.Event) {
	f.mu.Lock()
	for _, ev := range events {
		if ev.Mask&watch.Overflow != 0 {
			f.full = true
			continue
		}
		dir, known := f.watches[ev.Watch]
		if !known {
			continue
		}
		if ev.Mask&watch.Ignored != 0 {
			delete(f.watches, ev.Watch)
			if f.watched[dir] == ev.Watch {
				delete(f.watched, dir)
			}
			continue
		}
		if ev.Name == "" {
			// The watched folder itself went away; for the root, reconnect.
			if dir == "" && ev.Mask&(watch.DeleteSelf|watch.MoveSelf|watch.Unmount) != 0 {
				f.full = true
			}
			continue
		}
		child := catalog.Join(dir, ev.Name)
		if f.dirty == nil {
			f.dirty, f.trees, f.movedFrom = map[string]bool{}, map[string]bool{}, map[uint32]string{}
		}
		if f.movedFrom == nil {
			f.movedFrom = map[uint32]string{}
		}
		if f.trees == nil {
			f.trees = map[string]bool{}
		}
		f.dirty[dir] = true
		switch {
		case ev.Mask&watch.MovedFrom != 0:
			f.movedFrom[ev.Cookie] = child
		case ev.Mask&watch.MovedTo != 0:
			if from, ok := f.movedFrom[ev.Cookie]; ok {
				delete(f.movedFrom, ev.Cookie)
				f.moves = append(f.moves, catalogMove{from: from, to: child})
			} else if ev.Mask&watch.IsDir != 0 {
				f.trees[child] = true
			}
		case ev.Mask&watch.Create != 0 && ev.Mask&watch.IsDir != 0:
			f.trees[child] = true
		}
	}
	f.mu.Unlock()
	f.poke()
}

// poll reads again only the folders whose modified time changed.
func (f *indexedFolder) poll(ctx context.Context) error {
	f.mu.Lock()
	fsys, root, rootTime := f.fs, f.root, f.rootTime
	f.mu.Unlock()
	info, err := fsys.Stat(root)
	if err != nil {
		return err
	}
	if !info.ModTime().Equal(rootTime) {
		f.mu.Lock()
		f.rootTime = info.ModTime()
		f.mu.Unlock()
		f.markDirty("")
	}
	dirs, err := f.c.store.Dirs(ctx, f.ID)
	if err != nil {
		return err
	}
	for rel, stored := range dirs {
		if ctx.Err() != nil {
			return nil
		}
		info, err := fsys.Stat(filepath.Join(root, filepath.FromSlash(rel)))
		switch {
		case err != nil:
			f.markDirty(catalog.Parent(rel))
		case !info.ModTime().Equal(stored):
			f.markDirty(rel)
			// The folder's own row keeps the time its contents were read at.
			row, err := f.c.store.Lookup(ctx, f.ID, rel)
			if err == nil {
				row.ModTime = info.ModTime()
				_, _, _ = f.c.store.Put(ctx, row.Entry)
			}
		}
	}
	return nil
}

// readDetails reads files' contents for the catalog, two at a time.
func (c *CatalogService) readDetails() {
	jobs := make(chan catalog.Row)
	var workers sync.WaitGroup
	for range 2 {
		workers.Go(func() {
			for row := range jobs {
				c.readOne(row)
			}
		})
	}
	defer func() {
		close(jobs)
		workers.Wait()
	}()
	for {
		if c.ctx.Err() != nil {
			return
		}
		var rows []catalog.Row
		if !c.isPaused() {
			var err error
			rows, err = c.store.PendingDetails(c.ctx, 64)
			if err != nil && c.ctx.Err() == nil {
				log.Warn().Err(err).Msg("Could not list files to read")
			}
		}
		sent := 0
		for _, row := range rows {
			f, ok := c.folder(row.Folder)
			if !ok || f.realRoot() == "" {
				continue
			}
			select {
			case jobs <- row:
				sent++
			case <-c.ctx.Done():
				return
			}
		}
		if sent > 0 {
			c.changed()
			continue
		}
		select {
		case <-c.ctx.Done():
			return
		case <-c.details:
		case <-time.After(30 * time.Second):
		}
	}
}

const detailsTimeout = 2 * time.Minute

func (c *CatalogService) readOne(row catalog.Row) {
	f, ok := c.folder(row.Folder)
	if !ok {
		return
	}
	skip := catalog.Details{State: catalog.DetailsSkipped}
	if !f.readsContents() || row.Hidden || row.InsideHidden {
		_, _ = c.store.SetDetails(c.ctx, row.ID, row.Entry, skip, nil)
		return
	}
	file, _, err := f.openRow(row)
	if err != nil {
		if !errors.Is(err, errStaleRow) {
			_, _ = c.store.SetDetails(c.ctx, row.ID, row.Entry, catalog.Details{State: catalog.DetailsFailed}, nil)
		}
		return
	}
	defer file.Close()
	ctx, cancel := context.WithTimeout(c.ctx, detailsTimeout)
	defer cancel()
	result, err := extract.Read(ctx, file, row.Size, row.Name)
	if err != nil {
		log.Debug().Err(err).Str("file", row.Name).Msg("Could not read a file for the catalog")
	}
	if !f.readsContents() {
		return
	}
	stored, err := c.store.SetDetails(c.ctx, row.ID, row.Entry, result.Details, result.Parts)
	if err != nil || !stored {
		return
	}
	row.Details = result.Details
	c.proc.consider(row, result)
	if row.Kind == catalog.KindImage || row.Kind == catalog.KindVideo {
		select {
		case c.thumbs <- row:
		default:
			// The gallery renders the rest when someone looks.
		}
	}
}

// GalleryThumbnailSize is the box the gallery asks thumbnails for. Those are
// made ahead, as files are read, so a first look at the gallery is quick.
const GalleryThumbnailSize = 512

func (c *CatalogService) thumbnailDisk() *thumbnailDisk {
	if c.cfg.Thumbnails == nil {
		return nil
	}
	return c.cfg.Thumbnails.disk
}

// makeThumbnails renders gallery thumbnails one at a time, behind people's
// own thumbnail requests.
func (c *CatalogService) makeThumbnails() {
	disk := c.thumbnailDisk()
	media := newMediaThumbnails()
	for {
		var row catalog.Row
		select {
		case <-c.ctx.Done():
			return
		case row = <-c.thumbs:
		}
		if disk == nil || c.isPaused() {
			continue
		}
		f, ok := c.folder(row.Folder)
		if !ok {
			continue
		}
		file, _, err := f.openRow(row)
		if err != nil {
			continue
		}
		id, ok := openFileIdentity(file)
		name := diskKey(id, row.Size, row.ModTime, GalleryThumbnailSize, GalleryThumbnailSize)
		if ok && !disk.has(name) {
			select {
			case c.cfg.Thumbnails.slots <- struct{}{}:
				info := model.FileInfo{Name: row.Name, Size: row.Size, ModTime: row.ModTime}
				ctx, cancel := context.WithTimeout(c.ctx, 30*time.Second)
				if content, err := media.render(ctx, file, &info, GalleryThumbnailSize, GalleryThumbnailSize); err == nil {
					disk.put(name, content)
				}
				cancel()
				<-c.cfg.Thumbnails.slots
			case <-c.ctx.Done():
			}
		}
		_ = file.Close()
	}
}
