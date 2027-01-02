package service

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"path"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/rs/zerolog/log"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// Catalog errors.
var (
	ErrCatalogFolderNotFound = errors.New("indexed folder not found")
	ErrCatalogFolderExists   = errors.New("this folder is already indexed")
	ErrCatalogFolderOverlaps = errors.New("this folder is inside or around an indexed folder")
	ErrCatalogInvalid        = errors.New("invalid catalog request")
	ErrSmartFolderNotFound   = errors.New("smart folder not found")
	ErrCollectionNotFound    = errors.New("collection not found")
	ErrProcessingLocked      = errors.New("processing is set in the server's configuration")
)

// DefaultCatalogPoll is how often unwatched folders are checked.
const DefaultCatalogPoll = 10 * time.Minute

// CatalogNotifier tells clients that the catalog changed.
type CatalogNotifier interface {
	BroadcastCatalogChanged(version uint64)
	BroadcastCatalogStatus(version uint64)
}

// CatalogConfig wires the catalog into the server.
type CatalogConfig struct {
	DataDir    string
	Mounts     func() []model.MountPoint
	Authorizer Authorizer
	// RequireOwner gates the owner's settings.
	RequireOwner func(username string) error
	// Files returns the filesystem that acts as account. Without NAS mode
	// every account shares one.
	Files      func(account string) (filesystem.FS, error)
	Notify     CatalogNotifier
	PollEvery  time.Duration
	Processing model.ProcessingConfig
	// Transport carries processor requests; tests replace it.
	Transport http.RoundTripper
	// Thumbnails, when it keeps thumbnails on disk, gets the gallery's made
	// ahead as files are read.
	Thumbnails *ThumbnailLimit
}

// CatalogService keeps the catalog of the folders owners chose to index, and
// answers search, gallery, smart folder and collection queries from it, each
// checked against what the asking person may open.
type CatalogService struct {
	cfg   CatalogConfig
	store *catalog.Store
	proc  *processing

	ctx    context.Context
	cancel context.CancelFunc
	wg     sync.WaitGroup

	mu         sync.Mutex
	paused     bool
	folders    map[int64]*indexedFolder
	exclusions []catalog.Exclusion

	version       atomic.Uint64
	statusVersion atomic.Uint64
	notify        chan struct{}
	details       chan struct{}
	thumbs        chan catalog.Row
}

// NewCatalogService opens the catalog in dataDir/catalog. Start begins indexing.
func NewCatalogService(cfg CatalogConfig) (*CatalogService, error) {
	if cfg.PollEvery <= 0 {
		cfg.PollEvery = DefaultCatalogPoll
	}
	store, err := catalog.Open(filepath.Join(cfg.DataDir, "catalog"))
	if err != nil {
		return nil, err
	}
	c := &CatalogService{
		cfg:     cfg,
		store:   store,
		folders: map[int64]*indexedFolder{},
		notify:  make(chan struct{}, 1),
		details: make(chan struct{}, 1),
		thumbs:  make(chan catalog.Row, 1024),
	}
	c.proc = newProcessing(c)
	return c, nil
}

// Start loads the indexed folders and begins watching them.
func (c *CatalogService) Start(ctx context.Context) error {
	c.ctx, c.cancel = context.WithCancel(ctx)
	paused, err := c.store.Setting(ctx, "paused", "0")
	if err != nil {
		return err
	}
	if seeded, err := c.store.Setting(ctx, "exclusions_seeded", ""); err != nil {
		return err
	} else if seeded == "" {
		for _, name := range DefaultExclusions {
			if _, err := c.store.AddExclusion(ctx, catalog.ExcludeName, name); err != nil && !errors.Is(err, catalog.ErrExists) {
				return err
			}
		}
		if err := c.store.SetSetting(ctx, "exclusions_seeded", "1"); err != nil {
			return err
		}
	}
	exclusions, err := c.store.Exclusions(ctx)
	if err != nil {
		return err
	}
	folders, err := c.store.Folders(ctx)
	if err != nil {
		return err
	}
	c.mu.Lock()
	c.paused = paused == "1"
	c.exclusions = exclusions
	for _, f := range folders {
		c.folders[f.ID] = newIndexedFolder(f)
	}
	c.mu.Unlock()
	for _, f := range folders {
		c.startFolder(f.ID)
	}
	c.wg.Go(c.notifier)
	for range 2 {
		c.wg.Go(c.readDetails)
	}
	c.wg.Go(c.proc.run)
	c.wg.Go(c.makeThumbnails)
	return nil
}

// Stop ends every watch and worker and closes the catalog.
func (c *CatalogService) Stop() {
	if c.cancel != nil {
		c.cancel()
	}
	// Folder goroutines take c.mu, so they are stopped without holding it.
	for _, f := range c.folderList() {
		f.stop()
	}
	c.wg.Wait()
	_ = c.store.Close()
}

// changed tells clients to fetch again, at most once a second.
func (c *CatalogService) changed() {
	c.version.Add(1)
	select {
	case c.notify <- struct{}{}:
	default:
	}
}

func (c *CatalogService) statusChanged() {
	c.statusVersion.Add(1)
	select {
	case c.notify <- struct{}{}:
	default:
	}
}

func (c *CatalogService) notifier() {
	var sentData, sentStatus uint64
	for {
		select {
		case <-c.ctx.Done():
			return
		case <-c.notify:
		}
		if c.cfg.Notify != nil {
			if v := c.version.Load(); v != sentData {
				sentData = v
				c.cfg.Notify.BroadcastCatalogChanged(v)
			}
			if v := c.statusVersion.Load(); v != sentStatus {
				sentStatus = v
				c.cfg.Notify.BroadcastCatalogStatus(v)
			}
		}
		select {
		case <-c.ctx.Done():
			return
		case <-time.After(time.Second):
		}
	}
}

func (c *CatalogService) requireOwner(actor string) error {
	if c.cfg.RequireOwner == nil {
		return nil
	}
	return c.cfg.RequireOwner(actor)
}

func (c *CatalogService) folder(id int64) (*indexedFolder, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	f, ok := c.folders[id]
	return f, ok
}

func (c *CatalogService) folderList() []*indexedFolder {
	c.mu.Lock()
	defer c.mu.Unlock()
	list := make([]*indexedFolder, 0, len(c.folders))
	for _, f := range c.folders {
		list = append(list, f)
	}
	return list
}

func (c *CatalogService) isPaused() bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.paused
}

// excluded reports whether an entry is left out of the catalog.
func (c *CatalogService) excluded(virtualPath, name string) bool {
	if IsTrashReservedPath(virtualPath) || name == model.TrashStorageDirName {
		return true
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	for _, e := range c.exclusions {
		switch e.Kind {
		case catalog.ExcludeName:
			if matched, _ := path.Match(strings.ToLower(e.Value), strings.ToLower(name)); matched {
				return true
			}
		case catalog.ExcludePath:
			if virtualPath == e.Value || strings.HasPrefix(virtualPath, e.Value+"/") {
				return true
			}
		}
	}
	return false
}

// DefaultExclusions are folders that hold build output and caches, which
// fill a catalog without helping anyone find a file.
var DefaultExclusions = []string{"node_modules", ".git", ".cache", "__pycache__", ".venv", "@eaDir", "#recycle", ".Trash-*", "$RECYCLE.BIN", ".thumbnails", "lost+found"}

// Status describes every indexed folder for the owner's settings.
func (c *CatalogService) Status(ctx context.Context, actor string) (model.CatalogStatus, error) {
	if err := c.requireOwner(actor); err != nil {
		return model.CatalogStatus{}, err
	}
	counts, err := c.store.Counts(ctx)
	if err != nil {
		return model.CatalogStatus{}, err
	}
	states, err := c.store.FolderStates(ctx)
	if err != nil {
		return model.CatalogStatus{}, err
	}
	consent, err := c.store.Consent(ctx, c.proc.key())
	if err != nil {
		return model.CatalogStatus{}, err
	}
	status := model.CatalogStatus{PollMinutes: int(c.cfg.PollEvery / time.Minute), Folders: []model.CatalogFolder{}, Exclusions: []model.CatalogExclusion{}}
	c.mu.Lock()
	status.Paused = c.paused
	for _, e := range c.exclusions {
		status.Exclusions = append(status.Exclusions, model.CatalogExclusion{ID: e.ID, Kind: e.Kind, Value: e.Value})
	}
	c.mu.Unlock()
	for _, f := range c.folderList() {
		view := c.describeFolder(f, status.Paused)
		view.Files, view.Pending = counts[f.ID].Files, counts[f.ID].Pending
		if st, ok := states[f.ID]; ok && !st.ScannedAt.IsZero() {
			at := st.ScannedAt
			view.ScannedAt = &at
		}
		if kinds := consent[f.ID]; kinds != nil {
			view.Consent = kinds
		}
		status.Folders = append(status.Folders, view)
	}
	sortFolders(status.Folders)
	status.Storage.SettingsBytes, status.Storage.CatalogBytes = c.store.Sizes()
	if disk := c.thumbnailDisk(); disk != nil {
		status.Storage.ThumbnailBytes = disk.size()
	}
	return status, nil
}

// describeFolder is a folder as Settings shows it.
func (c *CatalogService) describeFolder(f *indexedFolder, paused bool) model.CatalogFolder {
	view := f.describe(paused)
	if view.Watch.Kind == model.WatchPolling {
		view.Watch.EveryMinutes = int(c.cfg.PollEvery / time.Minute)
	}
	return view
}

func sortFolders(list []model.CatalogFolder) {
	for i := 1; i < len(list); i++ {
		for j := i; j > 0 && list[j].Path < list[j-1].Path; j-- {
			list[j], list[j-1] = list[j-1], list[j]
		}
	}
}

// AddFolder starts indexing a folder. In NAS mode BoxBox reads it as actor.
// Without readContents, contents are read unless the folder is on a network mount.
func (c *CatalogService) AddFolder(ctx context.Context, actor, virtualPath string, readContents *bool) (model.CatalogFolder, error) {
	if err := c.requireOwner(actor); err != nil {
		return model.CatalogFolder{}, err
	}
	fsys, err := c.cfg.Files(actor)
	if err != nil {
		return model.CatalogFolder{}, err
	}
	m := newMounts(fsys, c.cfg.Mounts)
	_, root, err := m.resolve(virtualPath, readExisting)
	if err != nil {
		return model.CatalogFolder{}, err
	}
	info, err := fsys.Stat(root)
	if err != nil {
		return model.CatalogFolder{}, err
	}
	if !info.IsDir() {
		return model.CatalogFolder{}, ErrNotDirectory
	}
	clean := model.NormalizeGrantPath(virtualPath)
	for _, other := range c.folderList() {
		if other.Path == clean {
			return model.CatalogFolder{}, ErrCatalogFolderExists
		}
		otherRoot := other.realRoot()
		if otherRoot == "" {
			if _, resolved, err := m.resolve(other.Path, readExisting); err == nil {
				otherRoot = resolved
			}
		}
		if otherRoot != "" && (within(otherRoot, root) || within(root, otherRoot)) {
			return model.CatalogFolder{}, fmt.Errorf("%w: %s", ErrCatalogFolderOverlaps, other.Path)
		}
	}
	read := readsContentsByDefault(root)
	if readContents != nil {
		read = *readContents
	}
	folder, err := c.store.AddFolder(ctx, clean, actor, read)
	if errors.Is(err, catalog.ErrExists) {
		return model.CatalogFolder{}, ErrCatalogFolderExists
	}
	if err != nil {
		return model.CatalogFolder{}, err
	}
	indexed := newIndexedFolder(folder)
	// Settings shows how the folder follows changes before it connects.
	indexed.watchMode = expectedWatch(fsys, root)
	c.proc.folderAdded(folder.ID)
	c.mu.Lock()
	c.folders[folder.ID] = indexed
	c.mu.Unlock()
	c.startFolder(folder.ID)
	c.statusChanged()
	return c.describeFolder(indexed, c.isPaused()), nil
}

// within reports whether path is root or below it.
func within(root, p string) bool {
	rel, err := filepath.Rel(root, p)
	return err == nil && rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator))
}

// CatalogFolderPatch changes how a folder is indexed. Nil fields stay.
type CatalogFolderPatch struct {
	ReadContents *bool
	// Consent replaces what the folder may send to the current processor.
	Consent *[]catalog.DataKind
}

func (c *CatalogService) UpdateFolder(ctx context.Context, actor string, id int64, patch CatalogFolderPatch) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	f, ok := c.folder(id)
	if !ok {
		return ErrCatalogFolderNotFound
	}
	if patch.ReadContents != nil {
		if !*patch.ReadContents {
			c.proc.invalidate(id)
		}
		if err := c.store.SetReadContents(ctx, id, *patch.ReadContents); err != nil {
			return err
		}
		f.setReadContents(*patch.ReadContents)
		if err := c.store.ResetFolderDetails(ctx, id, *patch.ReadContents); err != nil {
			return err
		}
		if *patch.ReadContents {
			c.wakeDetails()
		}
		f.requestScan()
		c.changed()
	}
	if patch.Consent != nil {
		for _, kind := range *patch.Consent {
			if !kind.Valid() {
				return fmt.Errorf("%w: unknown kind %q", ErrCatalogInvalid, kind)
			}
		}
		key := c.proc.key()
		if key == "" {
			return fmt.Errorf("%w: choose who processes data first", ErrCatalogInvalid)
		}
		c.proc.invalidate(id)
		if err := c.store.SetConsent(ctx, id, key, *patch.Consent, actor); err != nil {
			return err
		}
		c.proc.consentChanged(id)
	}
	c.statusChanged()
	return nil
}

// RemoveFolder stops indexing a folder and deletes what was read from it.
func (c *CatalogService) RemoveFolder(ctx context.Context, actor string, id int64) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	c.mu.Lock()
	f, ok := c.folders[id]
	delete(c.folders, id)
	c.mu.Unlock()
	if !ok {
		return ErrCatalogFolderNotFound
	}
	f.stop()
	c.proc.folderRemoved(id)
	if err := c.store.RemoveFolder(ctx, id); err != nil && !errors.Is(err, catalog.ErrNotFound) {
		return err
	}
	c.changed()
	c.statusChanged()
	return nil
}

// Rescan reads one folder again, or all with id 0.
func (c *CatalogService) Rescan(ctx context.Context, actor string, id int64) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	if id == 0 {
		for _, f := range c.folderList() {
			f.requestScan()
		}
		return nil
	}
	f, ok := c.folder(id)
	if !ok {
		return ErrCatalogFolderNotFound
	}
	f.requestScan()
	return nil
}

// SetPaused stops or resumes indexing and processing. Resuming reads every
// folder again, since changes went unseen.
func (c *CatalogService) SetPaused(ctx context.Context, actor string, paused bool) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	value := "0"
	if paused {
		value = "1"
	}
	if err := c.store.SetSetting(ctx, "paused", value); err != nil {
		return err
	}
	c.mu.Lock()
	c.paused = paused
	c.mu.Unlock()
	if paused {
		c.proc.cancelActive()
	} else {
		for _, f := range c.folderList() {
			f.requestScan()
		}
		c.wakeDetails()
		c.proc.wake()
	}
	c.statusChanged()
	return nil
}

func (c *CatalogService) AddExclusion(ctx context.Context, actor string, kind catalog.ExclusionKind, value string) (model.CatalogExclusion, error) {
	if err := c.requireOwner(actor); err != nil {
		return model.CatalogExclusion{}, err
	}
	value = strings.TrimSpace(value)
	switch kind {
	case catalog.ExcludeName:
		if value == "" || strings.ContainsAny(value, "/\\") || len(value) > 255 {
			return model.CatalogExclusion{}, fmt.Errorf("%w: a name pattern cannot contain slashes", ErrCatalogInvalid)
		}
		if _, err := path.Match(value, ""); err != nil {
			return model.CatalogExclusion{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
		}
	case catalog.ExcludePath:
		value = model.NormalizeGrantPath(value)
		if value == "" {
			return model.CatalogExclusion{}, fmt.Errorf("%w: choose a folder", ErrCatalogInvalid)
		}
	default:
		return model.CatalogExclusion{}, fmt.Errorf("%w: unknown exclusion kind", ErrCatalogInvalid)
	}
	e, err := c.store.AddExclusion(ctx, kind, value)
	if errors.Is(err, catalog.ErrExists) {
		return model.CatalogExclusion{}, fmt.Errorf("%w: already excluded", ErrCatalogInvalid)
	}
	if err != nil {
		return model.CatalogExclusion{}, err
	}
	c.mu.Lock()
	c.exclusions = append(c.exclusions, e)
	c.mu.Unlock()
	// The next scan drops what the exclusion now covers.
	for _, f := range c.folderList() {
		f.requestScan()
	}
	c.statusChanged()
	return model.CatalogExclusion{ID: e.ID, Kind: e.Kind, Value: e.Value}, nil
}

func (c *CatalogService) RemoveExclusion(ctx context.Context, actor string, id int64) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	if err := c.store.RemoveExclusion(ctx, id); errors.Is(err, catalog.ErrNotFound) {
		return fmt.Errorf("%w: exclusion not found", ErrCatalogInvalid)
	} else if err != nil {
		return err
	}
	c.mu.Lock()
	kept := c.exclusions[:0]
	for _, e := range c.exclusions {
		if e.ID != id {
			kept = append(kept, e)
		}
	}
	c.exclusions = kept
	c.mu.Unlock()
	for _, f := range c.folderList() {
		f.requestScan()
	}
	c.statusChanged()
	return nil
}

// Rebuild deletes everything BoxBox read and indexes every folder again.
// Folders, consent, smart folders, collections and usage stay.
func (c *CatalogService) Rebuild(ctx context.Context, actor string) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	// Cancel and drain model work before deleting the catalog so late responses
	// cannot write onto reused file IDs after the fresh scan starts.
	c.proc.beginRebuild()
	defer c.proc.endRebuild()
	folders := c.folderList()
	for _, f := range folders {
		f.stop()
	}
	if err := c.store.Rebuild(); err != nil {
		return err
	}
	if disk := c.thumbnailDisk(); disk != nil {
		disk.clear()
	}
	c.mu.Lock()
	for _, f := range folders {
		if current, ok := c.folders[f.ID]; ok && current == f {
			c.folders[f.ID] = newIndexedFolder(f.Folder)
		}
	}
	c.mu.Unlock()
	for _, f := range folders {
		c.startFolder(f.ID)
	}
	c.changed()
	c.statusChanged()
	log.Info().Msg("Catalog rebuild started")
	return nil
}

// ForgetProcessed deletes what the processor produced for a folder, or for
// all with id 0, and withdraws that folder's consent so nothing is sent again.
func (c *CatalogService) ForgetProcessed(ctx context.Context, actor string, id int64) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	if id != 0 {
		if _, ok := c.folder(id); !ok {
			return ErrCatalogFolderNotFound
		}
	}
	// Cancel any active model call immediately, then hold writeMu while
	// clearing derived data and consent so a late response cannot write back.
	c.proc.invalidate(id)
	c.proc.writeMu.Lock()
	c.proc.invalidate(id)
	err := c.store.ForgetProcessed(ctx, id)
	if err == nil {
		key := c.proc.key()
		for _, f := range c.folderList() {
			if (id == 0 || f.ID == id) && key != "" {
				if err = c.store.SetConsent(ctx, f.ID, key, nil, actor); err != nil {
					break
				}
			}
		}
	}
	if err == nil {
		err = c.proc.load(ctx)
	}
	c.proc.writeMu.Unlock()
	if err != nil {
		return err
	}
	c.changed()
	c.statusChanged()
	return nil
}

// FileChanges hears of the changes BoxBox makes to files, so the catalog
// follows them without waiting for a timer.
type FileChanges interface {
	Changed(virtualPaths ...string)
	Moved(from, to string)
	MovedBatch(moves []catalog.PathMove)
	// Listed says someone opened a folder, which is read again if it is
	// checked on a timer.
	Listed(virtualDir string)
}

var _ FileChanges = (*CatalogService)(nil)

// Listed reads a folder again when it is checked on a timer: someone looking
// at it should see the catalog agree.
func (c *CatalogService) Listed(virtualDir string) {
	for _, f := range c.folderList() {
		if rel, ok := f.relOf(virtualDir); ok && f.polling() {
			f.markDirty(rel)
		}
	}
}

// Changed marks paths BoxBox itself wrote, so folders checked on a timer see
// them at once. Watched folders hear of them from the kernel too.
func (c *CatalogService) Changed(virtualPaths ...string) {
	for _, p := range virtualPaths {
		for _, f := range c.folderList() {
			if rel, ok := f.relOf(p); ok {
				f.markDirty(catalog.Parent(rel))
			}
		}
	}
}

// Moved records a rename or move BoxBox made, so collections follow it.
func (c *CatalogService) Moved(from, to string) {
	c.MovedBatch([]catalog.PathMove{{From: from, To: to}})
}

// MovedBatch records one or more renames or moves simultaneously against the
// original collection paths, and suppresses duplicate watcher replays.
func (c *CatalogService) MovedBatch(moves []catalog.PathMove) {
	if len(moves) == 0 {
		return
	}
	batch := len(moves) > 1
	folders := c.folderList()
	perFolder := map[*indexedFolder][]catalogMove{}
	changed := make([]string, 0, len(moves)*2)
	for _, m := range moves {
		changed = append(changed, m.From, m.To)
		for _, f := range folders {
			relFrom, okFrom := f.relOf(m.From)
			relTo, okTo := f.relOf(m.To)
			if okFrom && okTo {
				perFolder[f] = append(perFolder[f], catalogMove{from: relFrom, to: relTo})
			}
		}
	}
	for f, fmoves := range perFolder {
		f.suppressMoves(fmoves, batch)
	}
	if err := c.store.MovePathsBatch(context.Background(), moves); err != nil {
		log.Warn().Err(err).Msg("Could not update collections after a move")
	}
	c.Changed(changed...)
}

func (c *CatalogService) wakeDetails() {
	select {
	case c.details <- struct{}{}:
	default:
	}
}
